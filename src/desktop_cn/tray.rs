//! The notification icon belongs to the running application, including while its UI is hidden.
use std::{ptr::{null,null_mut},sync::atomic::{AtomicBool,AtomicU8,Ordering}};
use windows_sys::{core::w,Win32::{Foundation::*,System::{LibraryLoader::GetModuleHandleW,Threading::{CreateMutexW,OpenProcess,QueryFullProcessImageNameW,PROCESS_QUERY_LIMITED_INFORMATION}},UI::{Shell::*,WindowsAndMessaging::*}}};

const CLASS:*const u16=w!("XStreamPad.CnNetworkTest.Tray");
const ICON:u32=WM_APP+41;
const OPEN:u32=WM_APP+42;
const QUIT:u32=WM_APP+43;
static EXIT:AtomicBool=AtomicBool::new(false);
static READY:AtomicBool=AtomicBool::new(false);
static STATE:AtomicU8=AtomicU8::new(0);
static DISPLAYED:AtomicU8=AtomicU8::new(255);
pub(crate) fn state(n:u8){STATE.store(n,Ordering::Release);}
pub(crate) fn exiting()->bool{EXIT.load(Ordering::Acquire)}
pub(crate) fn request_exit(){EXIT.store(true,Ordering::Release);}
// All copies and future versions share one instance in this Windows session.
const INSTANCE_KEY:&str="XStreamPad.Desktop.Singleton";
fn key()->&'static str{INSTANCE_KEY}
fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain([0]).collect()}
pub struct Instance(HANDLE);
impl Drop for Instance{fn drop(&mut self){if !self.0.is_null(){unsafe{CloseHandle(self.0);}}}}
fn activate_existing()->bool{unsafe{
    struct Existing{hwnd:HWND,pid:u32,tray:bool}
    unsafe extern "system" fn each(h:HWND,data:LPARAM)->i32{unsafe{
        let mut pid=0;GetWindowThreadProcessId(h,&mut pid);
        if pid==0 || pid==std::process::id(){return 1;}
        let mut class=[0u16;128];let n=GetClassNameW(h,class.as_mut_ptr(),class.len() as i32);
        let tray=String::from_utf16_lossy(&class[..n as usize])=="XStreamPad.CnNetworkTest.Tray";
        if !tray{
            let mut title=[0u16;128];let n=GetWindowTextW(h,title.as_mut_ptr(),title.len() as i32);
            if !matches!(String::from_utf16_lossy(&title[..n as usize]).as_str(),"X流柄"|"XStreamPad"){return 1;}
            let process=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,0,pid);
            if process.is_null(){return 1;}
            let mut path=[0u16;32768];let mut len=path.len() as u32;
            let ok=QueryFullProcessImageNameW(process,0,path.as_mut_ptr(),&mut len);CloseHandle(process);
            if ok==0 || !String::from_utf16_lossy(&path[..len as usize]).rsplit('\\').next()
                .is_some_and(|name|name.eq_ignore_ascii_case("xstreampad.exe")){return 1;}
        }
        *(data as *mut Existing)=Existing{hwnd:h,pid,tray};0
    }}
    let mut found=Existing{hwnd:null_mut(),pid:0,tray:false};
    EnumWindows(Some(each),&mut found as *mut _ as LPARAM);
    if found.hwnd.is_null(){return false;}
    AllowSetForegroundWindow(found.pid);
    if found.tray{PostMessageW(found.hwnd,OPEN,0,0);}else{
        ShowWindowAsync(found.hwnd,SW_RESTORE);SetForegroundWindow(found.hwnd);
    }
    true
}}
pub fn primary_instance()->Option<Instance>{unsafe{
    let k=key();let m=CreateMutexW(null(),0,wide(&format!("Local\\{k}")).as_ptr());
    if m.is_null(){
        log::error!("single-instance lock unavailable: {}",std::io::Error::last_os_error());
        rfd::MessageDialog::new().set_title("X流柄")
            .set_description("无法确认软件的运行状态，本次启动已停止。请关闭已运行的 X流柄后重试。")
            .set_level(rfd::MessageLevel::Error).show();
        return None;
    }
    if GetLastError()==ERROR_ALREADY_EXISTS{
        for _ in 0..80 {
            if activate_existing(){break;}
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        CloseHandle(m);return None;
    }
    // Older builds did not use the shared mutex. Reuse their existing window, too.
    if activate_existing(){CloseHandle(m);None}else{Some(Instance(m))}
}}
fn tip()->&'static str{match STATE.load(Ordering::Acquire){1=>"X流柄 · 映射未启用 / 已挂起",2=>"X流柄 · 映射已启用",_=>"X流柄 · 正在运行"}}
unsafe fn notify(h:HWND,op:u32)->bool{unsafe{
    let mut n=NOTIFYICONDATAW{cbSize:std::mem::size_of::<NOTIFYICONDATAW>() as _,hWnd:h,uID:1,
        uFlags:NIF_ICON|NIF_MESSAGE|NIF_TIP,uCallbackMessage:ICON,
        hIcon:LoadIconW(GetModuleHandleW(null()),1usize as *const u16),..Default::default()};
    if n.hIcon.is_null(){n.hIcon=LoadIconW(null_mut(),IDI_APPLICATION);}
    for (dst,src) in n.szTip.iter_mut().zip(tip().encode_utf16()){*dst=src;}
    Shell_NotifyIconW(op,&n)!=0
}}
unsafe extern "system" fn proc(h:HWND,msg:u32,wp:WPARAM,lp:LPARAM)->LRESULT{unsafe{
    let root=GetWindowLongPtrW(h,GWLP_USERDATA) as HWND;
    match msg{
        OPEN|QUIT if !root.is_null()=>{
            if msg==QUIT{request_exit();}
            ShowWindowAsync(root,SW_RESTORE);SetForegroundWindow(root);
            if msg==QUIT{PostMessageW(root,WM_CLOSE,0,0);}return 0;
        }
        ICON if lp as u32==WM_LBUTTONDBLCLK=>{PostMessageW(h,OPEN,0,0);return 0;}
        ICON if lp as u32==WM_RBUTTONUP=>{
            let menu=CreatePopupMenu();if menu.is_null(){return 0;}
            AppendMenuW(menu,MF_STRING,1,w!("打开 X流柄"));AppendMenuW(menu,MF_STRING,2,w!("退出 X流柄"));
            let mut p=POINT::default();GetCursorPos(&mut p);SetForegroundWindow(h);
            let id=TrackPopupMenu(menu,TPM_RETURNCMD|TPM_NONOTIFY|TPM_RIGHTBUTTON,p.x,p.y,0,h,null());
            DestroyMenu(menu);PostMessageW(h,WM_NULL,0,0);
            if id==1 || id==2{PostMessageW(h,if id==1{OPEN}else{QUIT},0,0);}return 0;
        }
        WM_TIMER=>{
            if !READY.load(Ordering::Acquire){
                READY.store(notify(h,NIM_ADD)||notify(h,NIM_MODIFY),Ordering::Release);
            } else {
                let state=STATE.load(Ordering::Acquire);
                if state!=DISPLAYED.load(Ordering::Relaxed) {
                    if notify(h,NIM_MODIFY){DISPLAYED.store(state,Ordering::Relaxed);}
                    else{READY.store(false,Ordering::Release);}
                }
            }
            return 0;
        }
        _=>{}
    }
    static TASKBAR:std::sync::OnceLock<u32>=std::sync::OnceLock::new();
    if msg==*TASKBAR.get_or_init(||RegisterWindowMessageW(w!("TaskbarCreated"))){
        READY.store(notify(h,NIM_ADD),Ordering::Release);return 0;
    }
    DefWindowProcW(h,msg,wp,lp)
}}
pub(crate) struct Tray{hwnd:usize,root:usize,last:u8}
impl Tray{
    pub fn new(root:usize)->Option<Self>{unsafe{
        let inst=GetModuleHandleW(null());
        let class=WNDCLASSW{lpfnWndProc:Some(proc),lpszClassName:CLASS,hInstance:inst,..Default::default()};
        RegisterClassW(&class);
        let h=CreateWindowExW(WS_EX_TOOLWINDOW,CLASS,wide(&key()).as_ptr(),WS_POPUP,0,0,0,0,null_mut(),null_mut(),inst,null());
        if h.is_null(){return None;}
        SetWindowLongPtrW(h,GWLP_USERDATA,root as isize);
        let ready=notify(h,NIM_ADD)||notify(h,NIM_MODIFY);READY.store(ready,Ordering::Release);log::debug!("notification icon registered={ready}");SetTimer(h,1,1000,None);
        Some(Self{hwnd:h as usize,root,last:STATE.load(Ordering::Acquire)})
    }}
    pub fn hide(&self)->bool{if !READY.load(Ordering::Acquire){return false;}
        unsafe{ShowWindowAsync(self.root as HWND,SW_HIDE);}true}
    pub fn refresh(&mut self){let n=STATE.load(Ordering::Acquire);
        if n!=self.last{unsafe{if notify(self.hwnd as HWND,NIM_MODIFY){self.last=n;}}}}
}
impl Drop for Tray{fn drop(&mut self){unsafe{let h=self.hwnd as HWND;KillTimer(h,1);notify(h,NIM_DELETE);DestroyWindow(h);READY.store(false,Ordering::Release);}}}
