//! The few Mach calls SketchyBar's IPC needs, declared by hand (libSystem).
//! Layouts follow SketchyBar's src/mach.h: a header, a descriptor count and one
//! out-of-line descriptor, 44 bytes; the receive buffer adds a trailer.
#![allow(non_camel_case_types, dead_code)]

use std::ffi::{c_char, c_void};

pub type kern_return_t = i32;
pub type mach_port_t = u32;
pub type mach_msg_return_t = i32;

pub const KERN_SUCCESS: kern_return_t = 0;
pub const MACH_MSG_SUCCESS: mach_msg_return_t = 0;
pub const MACH_RCV_TIMED_OUT: mach_msg_return_t = 0x1000_4003;
pub const MACH_SEND_INVALID_DEST: mach_msg_return_t = 0x1000_0003;

pub const MACH_PORT_NULL: mach_port_t = 0;
pub const MACH_PORT_RIGHT_RECEIVE: u32 = 1;
pub const MACH_MSG_TYPE_COPY_SEND: u32 = 19;
pub const MACH_MSG_TYPE_MAKE_SEND: u32 = 20;
pub const MACH_MSGH_BITS_COMPLEX: u32 = 0x8000_0000;
pub const MACH_MSGH_BITS_REMOTE_MASK: u32 = 0x0000_001f;

pub const MACH_SEND_MSG: i32 = 0x0000_0001;
pub const MACH_RCV_MSG: i32 = 0x0000_0002;
pub const MACH_SEND_TIMEOUT: i32 = 0x0000_0010;
pub const MACH_RCV_TIMEOUT: i32 = 0x0000_0100;
pub const MACH_MSG_TIMEOUT_NONE: u32 = 0;

pub const MACH_MSG_OOL_DESCRIPTOR: u8 = 1;
pub const MACH_MSG_VIRTUAL_COPY: u8 = 1;

pub const TASK_BOOTSTRAP_PORT: i32 = 4;
pub const MACH_PORT_LIMITS_INFO: i32 = 1;
pub const MACH_PORT_LIMITS_INFO_COUNT: u32 = 1;
pub const MACH_PORT_QLIMIT_LARGE: i32 = 1024;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct mach_msg_header_t {
    pub msgh_bits: u32,
    pub msgh_size: u32,
    pub msgh_remote_port: mach_port_t,
    pub msgh_local_port: mach_port_t,
    pub msgh_voucher_port: mach_port_t,
    pub msgh_id: i32,
}

/// `mach_msg_ool_descriptor_t` on LP64, under `#pragma pack(4)`: the pointer,
/// then four 8-bit bitfields (deallocate, copy, pad1, type, low byte first),
/// then the size.
#[repr(C, packed(4))]
#[derive(Clone, Copy)]
pub struct mach_msg_ool_descriptor_t {
    pub address: *mut c_void,
    pub deallocate: u8,
    pub copy: u8,
    pub pad1: u8,
    pub type_: u8,
    pub size: u32,
}

#[repr(C, packed(4))]
#[derive(Clone, Copy)]
pub struct Message {
    pub header: mach_msg_header_t,
    pub descriptor_count: u32,
    pub descriptor: mach_msg_ool_descriptor_t,
}

/// What a receive writes: the message plus room for any trailer the kernel adds.
#[repr(C, align(8))]
pub struct Buffer {
    pub message: Message,
    pub trailer: [u8; 256],
}

impl Buffer {
    pub fn zeroed() -> Self {
        // SAFETY: plain old data, all-zero is a valid (empty) message.
        unsafe { std::mem::zeroed() }
    }
}

const _: () = assert!(std::mem::size_of::<mach_msg_ool_descriptor_t>() == 16);
const _: () = assert!(std::mem::size_of::<Message>() == 44);

pub const fn msgh_bits_set(remote: u32, local: u32, voucher: u32, other: u32) -> u32 {
    (remote & 0x1f) | ((local & 0x1f) << 8) | ((voucher & 0x1f) << 16) | (other & !0x001f_1f1f)
}

extern "C" {
    static mach_task_self_: mach_port_t;
    pub fn task_get_special_port(
        task: mach_port_t,
        which: i32,
        port: *mut mach_port_t,
    ) -> kern_return_t;
    pub fn bootstrap_look_up(
        bp: mach_port_t,
        name: *const c_char,
        sp: *mut mach_port_t,
    ) -> kern_return_t;
    pub fn bootstrap_register(
        bp: mach_port_t,
        name: *const c_char,
        sp: mach_port_t,
    ) -> kern_return_t;
    pub fn mach_port_allocate(
        task: mach_port_t,
        right: u32,
        name: *mut mach_port_t,
    ) -> kern_return_t;
    pub fn mach_port_insert_right(
        task: mach_port_t,
        name: mach_port_t,
        poly: mach_port_t,
        poly_type: u32,
    ) -> kern_return_t;
    pub fn mach_port_set_attributes(
        task: mach_port_t,
        name: mach_port_t,
        flavor: i32,
        info: *mut i32,
        count: u32,
    ) -> kern_return_t;
    pub fn mach_port_mod_refs(
        task: mach_port_t,
        name: mach_port_t,
        right: u32,
        delta: i32,
    ) -> kern_return_t;
    pub fn mach_port_deallocate(task: mach_port_t, name: mach_port_t) -> kern_return_t;
    pub fn mach_msg(
        msg: *mut mach_msg_header_t,
        option: i32,
        send_size: u32,
        rcv_size: u32,
        rcv_name: mach_port_t,
        timeout: u32,
        notify: mach_port_t,
    ) -> mach_msg_return_t;
    pub fn mach_msg_destroy(msg: *mut mach_msg_header_t);
}

pub fn task_self() -> mach_port_t {
    // SAFETY: a process-wide constant libSystem sets before main.
    unsafe { mach_task_self_ }
}

pub fn bootstrap_port() -> Option<mach_port_t> {
    let mut bs = MACH_PORT_NULL;
    // SAFETY: out-pointer to a local.
    let kr = unsafe { task_get_special_port(task_self(), TASK_BOOTSTRAP_PORT, &mut bs) };
    (kr == KERN_SUCCESS).then_some(bs)
}
