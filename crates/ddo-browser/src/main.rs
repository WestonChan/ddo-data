#![allow(unsafe_code)]

use ddo_browser::BrowserSession;
use std::cell::RefCell;

thread_local! {
    static SESSION: RefCell<BrowserSession> = RefCell::default();
}

#[no_mangle]
pub extern "C" fn incoming_buffer(byte_count: usize) -> *mut u8 {
    SESSION.with_borrow_mut(|session| session.incoming_buffer(byte_count).as_mut_ptr())
}

#[no_mangle]
pub extern "C" fn open_database() -> bool {
    SESSION.with_borrow_mut(BrowserSession::open_database)
}

#[no_mangle]
pub extern "C" fn answer_request() -> bool {
    SESSION.with_borrow_mut(BrowserSession::answer_request)
}

#[no_mangle]
pub extern "C" fn outgoing_pointer() -> *const u8 {
    SESSION.with_borrow(|session| session.outgoing_bytes().as_ptr())
}

#[no_mangle]
pub extern "C" fn outgoing_byte_count() -> usize {
    SESSION.with_borrow(|session| session.outgoing_bytes().len())
}

fn main() {}
