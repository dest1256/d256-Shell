//! Pixel work of the tests (rendering a frame, saving it, comparing it with a baseline) runs where the renderer is the
//! same as for the baselines: Linux with the software Vulkan driver (lavapipe). On Windows the tests check the logic only;
//! set `D256_PIXEL_TESTS=1` to force the pixel work anywhere, `D256_PIXEL_TESTS=0` to switch it off.
#![allow(dead_code)]

pub fn on() -> bool {
    match std::env::var("D256_PIXEL_TESTS").as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => !cfg!(windows),
    }
}
