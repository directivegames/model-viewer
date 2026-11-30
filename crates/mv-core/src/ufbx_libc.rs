//! The C library functions ufbx calls in the web version. wasm32 has no C
//! library, so ufbx is compiled with `UFBX_NO_LIBC` and `UFBX_NO_STDIO`
//! (`.cargo/config.toml`), which makes it call these `ufbx_`-prefixed
//! functions instead of `<math.h>`, `<string.h>` and `malloc`. Files are
//! always given to ufbx in memory, so no file functions are needed.

use std::alloc::{Layout, alloc, dealloc, realloc};
use std::ffi::{c_char, c_int, c_void};

// -- Memory: ufbx passes the size of every block it reallocates or frees,
// which is what Rust's allocator needs.

/// ufbx checks that blocks are aligned to their size, up to 16 bytes.
const ALIGN: usize = 16;

fn layout(size: usize) -> Option<Layout> {
    Layout::from_size_align(size.max(1), ALIGN).ok()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ufbx_malloc(size: usize) -> *mut c_void {
    match layout(size) {
        Some(l) => unsafe { alloc(l).cast() },
        None => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ufbx_realloc(
    ptr: *mut c_void,
    old_size: usize,
    new_size: usize,
) -> *mut c_void {
    if ptr.is_null() {
        return unsafe { ufbx_malloc(new_size) };
    }
    match (layout(old_size), layout(new_size)) {
        (Some(old), Some(_)) => unsafe { realloc(ptr.cast(), old, new_size.max(1)).cast() },
        _ => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ufbx_free(ptr: *mut c_void, old_size: usize) {
    if let (false, Some(l)) = (ptr.is_null(), layout(old_size)) {
        unsafe { dealloc(ptr.cast(), l) }
    }
}

// -- <string.h>

#[unsafe(no_mangle)]
unsafe extern "C" fn ufbx_strlen(s: *const c_char) -> usize {
    let mut n = 0;
    while unsafe { *s.add(n) } != 0 {
        n += 1;
    }
    n
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ufbx_memcpy(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    unsafe { std::ptr::copy_nonoverlapping(src.cast::<u8>(), dst.cast::<u8>(), n) };
    dst
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ufbx_memmove(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    unsafe { std::ptr::copy(src.cast::<u8>(), dst.cast::<u8>(), n) };
    dst
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ufbx_memset(dst: *mut c_void, ch: c_int, n: usize) -> *mut c_void {
    unsafe { std::ptr::write_bytes(dst.cast::<u8>(), ch as u8, n) };
    dst
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ufbx_memchr(ptr: *const c_void, value: c_int, n: usize) -> *const c_void {
    let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), n) };
    match bytes.iter().position(|&b| b == value as u8) {
        Some(i) => unsafe { ptr.cast::<u8>().add(i).cast() },
        None => std::ptr::null(),
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ufbx_memcmp(a: *const c_void, b: *const c_void, n: usize) -> c_int {
    let a = unsafe { std::slice::from_raw_parts(a.cast::<u8>(), n) };
    let b = unsafe { std::slice::from_raw_parts(b.cast::<u8>(), n) };
    a.cmp(b) as c_int
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ufbx_strcmp(a: *const c_char, b: *const c_char) -> c_int {
    unsafe { ufbx_strncmp(a, b, usize::MAX) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ufbx_strncmp(a: *const c_char, b: *const c_char, n: usize) -> c_int {
    for i in 0..n {
        let (x, y) = unsafe { (*a.add(i) as u8, *b.add(i) as u8) };
        if x != y || x == 0 {
            return c_int::from(x) - c_int::from(y);
        }
    }
    0
}

// -- <math.h>

macro_rules! math {
    ($($name:ident($($arg:ident),*) = $body:expr;)*) => {
        $(
            #[unsafe(no_mangle)]
            extern "C" fn $name($($arg: f64),*) -> f64 {
                $body
            }
        )*
    };
}

math! {
    ufbx_sqrt(x) = x.sqrt();
    ufbx_sin(x) = x.sin();
    ufbx_cos(x) = x.cos();
    ufbx_tan(x) = x.tan();
    ufbx_asin(x) = x.asin();
    ufbx_acos(x) = x.acos();
    ufbx_atan(x) = x.atan();
    ufbx_atan2(y, x) = y.atan2(x);
    ufbx_pow(x, y) = x.powf(y);
    ufbx_fmin(a, b) = a.min(b);
    ufbx_fmax(a, b) = a.max(b);
    ufbx_fabs(x) = x.abs();
    ufbx_copysign(x, y) = x.copysign(y);
    ufbx_nextafter(x, y) = next_after(x, y);
    ufbx_rint(x) = x.round_ties_even();
    ufbx_floor(x) = x.floor();
    ufbx_ceil(x) = x.ceil();
}

#[unsafe(no_mangle)]
extern "C" fn ufbx_isnan(x: f64) -> c_int {
    x.is_nan() as c_int
}

/// C's `nextafter`: the next representable value after `x` towards `y`.
fn next_after(x: f64, y: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return x + y;
    }
    if x == y {
        return y;
    }
    if x == 0.0 {
        return f64::from_bits(1).copysign(y);
    }
    let bits = x.to_bits();
    let away = (y > x) == (x > 0.0);
    f64::from_bits(if away { bits + 1 } else { bits - 1 })
}
