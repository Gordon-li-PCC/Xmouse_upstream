//! Read-only Windows integrity query. Never requests elevation or changes permissions.
use std::ffi::c_void;
use windows_sys::Win32::{Foundation::{CloseHandle,HANDLE},System::Threading::{OpenProcess,PROCESS_QUERY_LIMITED_INFORMATION}};
#[link(name="advapi32")]extern "system"{
    fn OpenProcessToken(p:HANDLE,access:u32,t:*mut HANDLE)->i32;
    fn GetTokenInformation(t:HANDLE,class:i32,buf:*mut c_void,cap:u32,len:*mut u32)->i32;
    fn GetSidSubAuthorityCount(sid:*const c_void)->*const u8;
    fn GetSidSubAuthority(sid:*const c_void,i:u32)->*const u32;
}
struct Handle(HANDLE);impl Drop for Handle{fn drop(&mut self){unsafe{CloseHandle(self.0);}}}
fn level(pid:u32)->Option<u32>{unsafe{
    let p=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,0,pid);if p.is_null(){return None}let p=Handle(p);
    let mut t=std::ptr::null_mut();if OpenProcessToken(p.0,8,&mut t)==0{return None}let t=Handle(t);
    let mut b=[0usize;64];let mut size=0;
    if GetTokenInformation(t.0,25,b.as_mut_ptr().cast(),std::mem::size_of_val(&b) as u32,&mut size)==0{return None}
    let sid=b[0] as *const c_void;let n=*GetSidSubAuthorityCount(sid);if n==0{return None}Some(*GetSidSubAuthority(sid,u32::from(n-1)))
}}
pub(crate) fn target_higher(pid:u32)->bool{level(std::process::id()).zip(level(pid)).is_some_and(|(a,b)|a<b)}
