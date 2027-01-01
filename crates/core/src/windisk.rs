//! The physical disks of a Windows computer, read with plain device requests. Every handle is opened with no access
//! rights, which is enough for these requests, so no administrator is needed. Nothing is ever written.
use crate::smart::{self, Life, Report};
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
use windows_sys::Win32::System::Power::GetDevicePowerState;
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

const BUS_ATA: i32 = 3;
const BUS_SATA: i32 = 11;
/// `StorageDeviceProtocolSpecificProperty`, with the protocol and data types of `ntddstor.h`.
const PROTOCOL_PROPERTY: i32 = 50;
const PROTOCOL_ATA: u32 = 2;
const PROTOCOL_NVME: u32 = 3;
const DATA_LOG_PAGE: u32 = 2;

/// `STORAGE_PROPERTY_QUERY` with a `STORAGE_PROTOCOL_SPECIFIC_DATA` behind it, and room for the page.
#[repr(C)]
struct ProtocolQuery {
    property: i32,
    query: i32,
    protocol: u32,
    data: u32,
    request: u32,
    sub_request: u32,
    offset: u32,
    length: u32,
    returned: [u32; 4],
    page: [u8; 512],
}

impl Device {
    /// A page of 512 bytes the disk keeps about itself, asked through the storage driver: no access rights needed.
    fn log_page(&self, protocol: u32, request: u32, sub_request: u32) -> Option<[u8; 512]> {
        let ask = ProtocolQuery {
            property: PROTOCOL_PROPERTY,
            query: PropertyStandardQuery,
            protocol,
            data: DATA_LOG_PAGE,
            request,
            sub_request,
            offset: 40,
            length: 512,
            returned: [0; 4],
            page: [0; 512],
        };
        let mut buf = [0u64; 70];
        let got = self.ioctl(IOCTL_STORAGE_QUERY_PROPERTY, Some(&ask), &mut buf)?;
        // the answer: version and size (8 bytes), the protocol data (40), the page
        if got < 48 + 512 {
            return None;
        }
        // SAFETY: the buffer seen as bytes.
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), 48 + 512) };
        bytes[48..].try_into().ok()
    }

    /// Whether the disk is spun down, as far as the power manager knows: nothing is sent to it.
    fn asleep(&self) -> bool {
        let mut on = 1;
        // SAFETY: a valid handle and a number to be filled in.
        let ok = unsafe { GetDevicePowerState(self.0, &mut on) };
        ok != 0 && on == 0
    }
}

/// The page 2 of the NVMe log ("SMART / Health"): units of 512 000 bytes, numbers of 16 bytes.
fn nvme_life(page: &[u8; 512]) -> Life {
    let n = |at: usize| {
        let v = u128::from_le_bytes(page[at..at + 16].try_into().expect("16 bytes"));
        u64::try_from(v).ok()
    };
    let bytes = |at: usize| n(at).and_then(|v| v.checked_mul(512_000));
    // a page of zeros is no answer
    if page.iter().all(|b| *b == 0) {
        return Life::default();
    }
    Life {
        read: bytes(32),
        written: bytes(48),
        hours: n(128),
    }
}

/// The page 1 ("General Statistics") of the Device Statistics of a SATA disk: a qword per figure, of which bit 63
/// says "supported" and bit 62 "valid".
fn ata_life(page: &[u8; 512], sector: Option<u64>) -> Life {
    if page[2] != 1 {
        return Life::default();
    }
    let at = |offset: usize| {
        let q = u64::from_le_bytes(page[offset..offset + 8].try_into().expect("8 bytes"));
        (q >> 62 == 3).then_some(q & 0xFFFF_FFFF_FFFF)
    };
    let bytes = |offset: usize| at(offset).zip(sector).and_then(|(n, s)| n.checked_mul(s));
    Life {
        read: bytes(0x28),
        written: bytes(0x18),
        hours: at(0x10),
    }
}

/// What the disk says about its whole life, without administrator rights. The attributes 241 / 242 of a SATA disk
/// are not to be had so: only its Device Statistics.
pub fn life(num: u32) -> Option<Report> {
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
    let bus = unsafe { buf.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>().read() }.BusType;
    let found = match bus {
        BUS_NVME => d
            .log_page(PROTOCOL_NVME, 2, 0)
            .map(|p| nvme_life(&p))
            .unwrap_or_default(),
        BUS_ATA | BUS_SATA => {
            if d.asleep() {
                return Some(smart::report(Life::default(), "asleep", None));
            }
            let geometry: Option<DISK_GEOMETRY_EX> =
                d.answer(IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, None::<&u8>);
            let sector = geometry
                .map(|g| u64::from(g.Geometry.BytesPerSector))
                .filter(|s| *s > 0);
            // the log 04h, its page 1
            d.log_page(PROTOCOL_ATA, 4, 1)
                .map(|p| ata_life(&p, sector))
                .unwrap_or_default()
        }
        _ => Life::default(),
    };
    Some(smart::report(found, "silent", None))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pages_of_nvme_and_sata_disks_are_read() {
        let mut page = [0u8; 512];
        assert_eq!(nvme_life(&page), Life::default());
        page[32..48].copy_from_slice(&366_276u128.to_le_bytes());
        page[48..64].copy_from_slice(&407_513u128.to_le_bytes());
        page[128..144].copy_from_slice(&5u128.to_le_bytes());
        let l = nvme_life(&page);
        assert_eq!(
            (l.read, l.written, l.hours),
            (Some(187_533_312_000), Some(208_646_656_000), Some(5))
        );

        let mut page = [0u8; 512];
        let mut put = |offset: usize, v: u64| {
            page[offset..offset + 8].copy_from_slice(&(v | 0xC0 << 56).to_le_bytes())
        };
        put(0x10, 25_120);
        put(0x18, 42_550_932_630);
        put(0x28, 28_463_601_130);
        page[0] = 1;
        page[2] = 1;
        let l = ata_life(&page, Some(512));
        assert_eq!(
            (l.read, l.written, l.hours),
            (
                Some(28_463_601_130 * 512),
                Some(42_550_932_630 * 512),
                Some(25_120)
            )
        );
        // without the size of a sector the sectors are no bytes; a value marked not valid is none
        assert_eq!(ata_life(&page, None).written, None);
        page[0x10 + 7] = 0x80;
        assert_eq!(ata_life(&page, Some(512)).hours, None);
        page[2] = 0;
        assert_eq!(ata_life(&page, Some(512)), Life::default());
    }

    /// Reads only: every disk of the computer the tests run on, without administrator rights.
    #[test]
    fn the_disks_of_this_computer_are_asked() {
        for n in numbers() {
            let model = props(n).map(|p| p.model).unwrap_or_default();
            eprintln!("disk {n} {model}: {:?}", life(n));
        }
    }
}
