//! Conversions from [`Resolution`] to smithay's coordinate types.

use smithay::utils::{Buffer, Logical, Physical, Size};
use wayai_core::Resolution;

fn sides(resolution: Resolution) -> (i32, i32) {
    let side = |value: u32| {
        i32::try_from(value).expect("Resolution::MAX_SIDE fits in i32, so every side does")
    };
    (side(resolution.width()), side(resolution.height()))
}

pub fn logical_size(resolution: Resolution) -> Size<i32, Logical> {
    sides(resolution).into()
}

pub fn physical_size(resolution: Resolution) -> Size<i32, Physical> {
    sides(resolution).into()
}

pub fn buffer_size(resolution: Resolution) -> Size<i32, Buffer> {
    sides(resolution).into()
}
