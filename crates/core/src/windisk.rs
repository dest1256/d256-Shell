//! The physical disks of a Windows computer, read with plain device requests. Every handle is opened with no access
//! rights, which is enough for these requests, so no administrator is needed. Nothing is ever written.
use std::ffi::c_void;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Ioctl::{
    PropertyStandardQuery, StorageDeviceProperty, StorageDeviceSeekPenaltyProperty,
    StorageDeviceTemperatureProperty, DEVICE_SEEK_PENALTY_DESCRIPTOR, DISK_GEOMETRY_EX,
    DISK_PERFORMANCE, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IOCTL_DISK_PERFORMANCE,
    IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY,
    STORAGE_TEMPERATURE_DATA_DESCRIPTOR, VOLUME_DISK_EXTENTS,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

/// Disk numbers may have gaps (a USB disk taken out): all of this range is asked.
const MAX_DISKS: u32 = 64;
/// `CTL_CODE('V', 0, METHOD_BUFFERED, FILE_ANY_ACCESS)`; not among the constants of `windows-sys`.
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;
const BUS_NVME: i32 = 17;
/// Mounted VHD files are not physical disks.
const BUS_VIRTUAL: i32 = 14;
const BUS_FILE_BACKED_VIRTUAL: i32 = 15;

struct Device(HANDLE);

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful CreateFileW and is closed once.
        unsafe { CloseHandle(self.0) };
    }
}

impl Device {
    fn open(path: &str) -> Option<Self> {
        let w: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        // SAFETY: a NUL-terminated path; no access rights are asked for.
        let h = unsafe {
            CreateFileW(
                w.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        (h != INVALID_HANDLE_VALUE).then_some(Self(h))
    }

    fn disk(num: u32) -> Option<Self> {
        Self::open(&format!("\\\\.\\PhysicalDrive{num}"))
    }

    /// One device request; the answer goes into `out`. The number of bytes of the answer.
    fn ioctl<I>(&self, code: u32, input: Option<&I>, out: &mut [u64]) -> Option<usize> {
        let (inp, inlen) = input.map_or((std::ptr::null(), 0), |i| {
            (
                (i as *const I).cast::<c_void>(),
                std::mem::size_of::<I>() as u32,
            )
        });
        let mut got = 0u32;
        // SAFETY: both buffers are valid for the lengths passed; the call is synchronous.
        let ok = unsafe {
            DeviceIoControl(
                self.0,
                code,
                inp,
                inlen,
                out.as_mut_ptr().cast(),
                std::mem::size_of_val(out) as u32,
                &mut got,
                std::ptr::null_mut(),
            )
        };
        (ok != 0).then_some(got as usize)
    }

    /// An answer that is one plain structure (`u64` elements keep the buffer aligned for it).
    fn answer<I, T: Copy>(&self, code: u32, input: Option<&I>) -> Option<T> {
        let mut buf = [0u64; 64];
        debug_assert!(std::mem::size_of::<T>() <= std::mem::size_of_val(&buf));
        let got = self.ioctl(code, input, &mut buf)?;
        // the fixed part must be there; trailing array elements and padding may be missing
        // SAFETY: T is a plain C structure, the buffer is zeroed, aligned and at least as large.
        (got >= 8).then(|| unsafe { buf.as_ptr().cast::<T>().read() })
    }
}

/// What a disk has done since the computer started.
#[derive(Debug, Clone, Copy)]
pub struct Activity {
    pub reads: u64,
    pub read_bytes: u64,
    pub read_ms: u64,
    pub writes: u64,
    pub write_bytes: u64,
    pub write_ms: u64,
    pub busy_ms: u64,
    pub queue: u64,
}

pub fn activity(num: u32) -> Option<Activity> {
    let p: DISK_PERFORMANCE = Device::disk(num)?.answer(IOCTL_DISK_PERFORMANCE, None::<&u8>)?;
    let n = |v: i64| v.max(0) as u64;
    Some(Activity {
        reads: u64::from(p.ReadCount),
        read_bytes: n(p.BytesRead),
        read_ms: n(p.ReadTime) / 10_000,
        writes: u64::from(p.WriteCount),
        write_bytes: n(p.BytesWritten),
        write_ms: n(p.WriteTime) / 10_000,
        busy_ms: n(p.QueryTime.saturating_sub(p.IdleTime)) / 10_000,
        queue: u64::from(p.QueueDepth),
    })
}

/// What a disk is.
#[derive(Debug, Clone, Default)]
pub struct Props {
    /// "NVMe", "SSD", "HDD" or "" when the disk does not say.
    pub kind: &'static str,
    pub model: String,
    pub size: Option<u64>,
    pub temp: Option<i32>,
}

fn query(id: i32) -> STORAGE_PROPERTY_QUERY {
    STORAGE_PROPERTY_QUERY {
        PropertyId: id,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    }
}

/// `None`: no such disk, no medium in it, or not a physical one.
pub fn props(num: u32) -> Option<Props> {
    let d = Device::disk(num)?;
    let mut buf = [0u64; 128];
    let got = d.ioctl(
        IOCTL_STORAGE_QUERY_PROPERTY,
        Some(&query(StorageDeviceProperty)),
        &mut buf,
    )?;
    if got < std::mem::size_of::<STORAGE_DEVICE_DESCRIPTOR>() {
        return None;
    }
    // SAFETY: the descriptor is at the start of the aligned buffer and `got` covers it.
    let desc = unsafe { buf.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>().read() };
    if desc.BusType == BUS_VIRTUAL || desc.BusType == BUS_FILE_BACKED_VIRTUAL {
        return None;
    }
    // SAFETY: the same buffer seen as bytes.
    let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), got.min(1024)) };
    let text = |off: u32| -> String {
        let Some(tail) = (off > 0).then(|| bytes.get(off as usize..)).flatten() else {
            return String::new();
        };
        let end = tail.iter().position(|b| *b == 0).unwrap_or(tail.len());
        String::from_utf8_lossy(&tail[..end]).trim().to_owned()
    };
    let (vendor, product) = (text(desc.VendorIdOffset), text(desc.ProductIdOffset));
    let geometry: Option<DISK_GEOMETRY_EX> =
        d.answer(IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, None::<&u8>);
    // an empty card reader has no geometry
    let size = geometry
        .map(|g| g.DiskSize.max(0) as u64)
        .filter(|s| *s > 0)?;
    let penalty: Option<DEVICE_SEEK_PENALTY_DESCRIPTOR> = d.answer(
        IOCTL_STORAGE_QUERY_PROPERTY,
        Some(&query(StorageDeviceSeekPenaltyProperty)),
    );
    let kind = if desc.BusType == BUS_NVME {
        "NVMe"
    } else {
        match penalty {
            Some(p) if p.IncursSeekPenalty => "HDD",
            Some(_) => "SSD",
            None => "",
        }
    };
    let temp: Option<STORAGE_TEMPERATURE_DATA_DESCRIPTOR> = d.answer(
        IOCTL_STORAGE_QUERY_PROPERTY,
        Some(&query(StorageDeviceTemperatureProperty)),
    );
    let temp = temp
        .filter(|t| t.InfoCount > 0)
        .map(|t| i32::from(t.TemperatureInfo[0].Temperature))
        .filter(|c| (1..120).contains(c));
    Some(Props {
        kind,
        model: format!("{vendor} {product}").trim().to_owned(),
        size: Some(size),
        temp,
    })
}

/// The numbers of the disks that answer.
pub fn numbers() -> impl Iterator<Item = u32> {
    (0..MAX_DISKS).filter(|n| Device::disk(*n).is_some())
}

/// The disks a local volume lies on (several for a spanned, striped or mirrored one). `letter` is "C:".
pub fn volume_disks(letter: &str) -> Vec<u32> {
    let Some(v) = Device::open(&format!("\\\\.\\{letter}")) else {
        return Vec::new();
    };
    let mut buf = [0u64; 128];
    if v.ioctl(IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, None::<&u8>, &mut buf)
        .is_none()
    {
        return Vec::new();
    }
    let ext = buf.as_ptr().cast::<VOLUME_DISK_EXTENTS>();
    // SAFETY: the request filled the structure; the count is limited to what fits in the buffer.
    let mut out: Vec<u32> = unsafe {
        let count = ((*ext).NumberOfDiskExtents as usize).min(40);
        let first = std::ptr::addr_of!((*ext).Extents)
            .cast::<windows_sys::Win32::System::Ioctl::DISK_EXTENT>();
        (0..count).map(|i| (*first.add(i)).DiskNumber).collect()
    };
    out.sort_unstable();
    out.dedup();
    out
}
