//! Narrow PlayStation adapter. The C++ core owns protocol state; this worker
//! owns its lifetime, encrypted persistence and the application's media queues.
//! No console, token or pairing is shared with the Xbox/Veyra sessions.

use std::{path::PathBuf, sync::{Arc, Mutex, mpsc}, time::{Duration, Instant}};
use anyhow::{bail, Result};
use serde::Deserialize;
use crate::{mapper::PadFrame, stream::{Phase, Repaint, Shared}, video::VideoIn};

#[derive(Clone, Default, Deserialize)]
pub struct PairedConsole {
    pub id: String,
    pub name: String,
    pub address: String,
    pub generation: u32,
}
#[derive(Clone, Deserialize)]
pub struct AccountConsole { pub name: String, pub enabled: bool, pub generation: u32 }
#[derive(Clone, Default)]
pub struct State {
    pub ready: bool,
    pub busy: bool,
    pub account: Option<String>,
    pub detail: String,
    pub error: Option<String>,
    pub approval: Option<(String, String)>,
    pub paired: Vec<PairedConsole>,
    pub account_hosts: Vec<AccountConsole>,
    pub last_paired: Option<String>,
    pub login_pin_needed: bool,
    pub streaming: bool,
}
enum Command {
    Login, Logout, AccountHosts(u32), Pair(String, u32, String),
    Start(String, String, u32, Arc<Shared>), LoginPin(String), Shutdown,
}

pub struct Controller {
    tx: mpsc::Sender<Command>,
    state: Arc<Mutex<State>>,
    #[cfg(windows)]
    cancel: Arc<Mutex<Option<native::Cancellation>>>,
    worker: Option<std::thread::JoinHandle<()>>,
    presented: Arc<std::sync::atomic::AtomicU64>,
}
impl Controller {
    pub fn new(directory: PathBuf, repaint: Repaint) -> Self {
        let (tx, rx)=mpsc::channel();
        let state=Arc::new(Mutex::new(State {busy:true,detail:"正在加载 PS 串流组件…".into(),..Default::default()}));
        let presented=Arc::new(std::sync::atomic::AtomicU64::new(0));
        #[cfg(windows)]
        let cancel=Arc::new(Mutex::new(None));
        #[cfg(windows)]
        let worker={let state=state.clone();let cancel=cancel.clone();let presented=presented.clone();Some(std::thread::spawn(move || native::run(directory,repaint,rx,state,cancel,presented)))};
        #[cfg(not(windows))]
        let worker={let _=(directory,repaint,rx);let mut s=state.lock().unwrap();s.busy=false;s.error=Some("PS 测试组件目前只支持 Windows x64。".into());None};
        Self {tx,state,#[cfg(windows)]cancel,worker,presented}
    }
    pub fn snapshot(&self)->State {self.state.lock().unwrap().clone()}
    fn submit(&self,command:Command)->Result<()> {
        let mut state=self.state.lock().unwrap();
        if !state.ready {bail!("PS 组件未加载，请检查测试程序旁的 xsp_ps.dll。");}
        if state.busy {bail!("请等待当前 PS 操作完成，或先取消。");}
        #[cfg(windows)]
        {let guard=self.cancel.lock().unwrap();if let Some(c)=*guard{unsafe{(c.reset)(c.engine as *mut _);}}}
        state.busy=true;state.error=None;state.last_paired=None;
        if self.tx.send(command).is_err(){state.busy=false;state.ready=false;bail!("PS 后台工作线程已退出，请重启软件。");}
        Ok(())
    }
    pub fn login(&self)->Result<()> {self.submit(Command::Login)}
    pub fn logout(&self)->Result<()> {self.submit(Command::Logout)}
    pub fn account_hosts(&self,generation:u32)->Result<()> {self.submit(Command::AccountHosts(generation))}
    pub fn pair(&self,address:&str,generation:u32,pin:&str)->Result<()> {
        lan_address(address)?;
        if ![4,5].contains(&generation)||pin.len()!=8||!pin.bytes().all(|b|b.is_ascii_digit()){bail!("请选择 PS4 / PS5，填写 8 位配对码。");}
        self.submit(Command::Pair(address.into(),generation,pin.into()))
    }
    pub fn start(&self,id:&str,address:&str,bitrate:u32,shared:Arc<Shared>)->Result<()> {
        lan_address(address)?;
        if id.len()!=12||!id.bytes().all(|b|b.is_ascii_hexdigit()){bail!("请先配对并选择 PS 主机。");}
        self.submit(Command::Start(id.into(),address.into(),bitrate,shared))
    }
    pub fn login_pin(&self,pin:&str)->Result<()> {
        if pin.len()!=4||!pin.bytes().all(|b|b.is_ascii_digit()){bail!("主机登录密码需要 4 位数字。");}
        self.submit(Command::LoginPin(pin.into()))
    }
    pub fn cancel(&self) {
        #[cfg(windows)]
        {let guard=self.cancel.lock().unwrap();if let Some(c)=*guard {unsafe{(c.call)(c.engine as *mut _);}}}
    }
    pub fn video_presented(&self){self.presented.fetch_add(1,std::sync::atomic::Ordering::Relaxed);}
}
impl Drop for Controller {
    fn drop(&mut self){self.cancel();let _=self.tx.send(Command::Shutdown);if let Some(worker)=self.worker.take(){let _=worker.join();}}
}

fn lan_address(address:&str)->Result<std::net::Ipv4Addr> {
    let ip:std::net::Ipv4Addr=address.parse().map_err(|_|anyhow::anyhow!("请填写主机的局域网 IPv4 地址，例如 192.168.1.20。"))?;
    if !ip.is_private()&&!ip.is_link_local(){bail!("PS 测试版仅支持家庭局域网内网 IP。");}
    if ip.octets()[3]==255 {bail!("请填写主机地址，不能使用广播地址。");}Ok(ip)
}

#[repr(C)]
struct PsPad {buttons:u32,lx:i16,ly:i16,rx:i16,ry:i16,lt:u8,rt:u8}
fn ps_pad(frame:PadFrame)->PsPad {
    use crate::profile::Action;
    // xHome and Chiaki have different bit layouts. Match by action, never by mask.
    let mut buttons=0;
    for (a,bit) in [(Action::A,0),(Action::B,1),(Action::X,2),(Action::Y,3),
        (Action::DPadLeft,4),(Action::DPadRight,5),(Action::DPadUp,6),(Action::DPadDown,7),
        (Action::LeftShoulder,8),(Action::RightShoulder,9),(Action::LeftThumb,10),(Action::RightThumb,11),
        (Action::Menu,12),(Action::View,13),(Action::Nexus,15)] {
        if frame.pressed(a){buttons|=1<<bit;}
    }
    let axis=|v:f32|{let v=if v.is_finite(){v.clamp(-1.,1.)}else{0.};(v*if v<0.{32768.}else{32767.}).round() as i16};
    let trigger=|v:f32|if v.is_finite(){(v.clamp(0.,1.)*255.).round() as u8}else{0};
    PsPad {buttons,lx:axis(frame.lx),ly:axis(frame.ly),rx:axis(frame.rx),ry:axis(frame.ry),lt:trigger(frame.lt),rt:trigger(frame.rt)}
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::{ffi::{c_void,CString},os::windows::ffi::OsStrExt,ptr, sync::atomic::Ordering};
    use windows_sys::Win32::{Foundation::{FreeLibrary,HMODULE},System::LibraryLoader::{LoadLibraryExW,GetProcAddress,LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,LOAD_LIBRARY_SEARCH_SYSTEM32}};
    type Handle=*mut c_void;
    type Event=unsafe extern "C" fn(Handle,u32,i32,*const u8,usize,*const u8,usize);
    type Save=unsafe extern "C" fn(Handle,*const u8,usize)->i32;
    type Video=unsafe extern "C" fn(Handle,*const u8,usize,*const u8,usize,u32)->i32;
    type Audio=unsafe extern "C" fn(Handle,*const u8,usize,u32,u32,u32,u32)->i32;
    #[repr(C)]
    struct Callbacks {abi:u32,size:u32,user:Handle,event:Event,save:Save,video:Video,audio:Audio}
    pub(super) struct Api {
        module:HMODULE,
        create:unsafe extern "C" fn(*const Callbacks,*const u8,usize,*const i8)->Handle,
        destroy:unsafe extern "C" fn(Handle),
        cancel:unsafe extern "C" fn(Handle),
        reset_cancel:unsafe extern "C" fn(Handle),
        login:unsafe extern "C" fn(Handle,*const i8)->i32,
        logout:unsafe extern "C" fn(Handle)->i32,
        hosts:unsafe extern "C" fn(Handle,u32)->i32,
        pair:unsafe extern "C" fn(Handle,*const i8,u32,*const i8)->i32,
        start:unsafe extern "C" fn(Handle,*const i8,*const i8,u32)->i32,
        stop:unsafe extern "C" fn(Handle),
        send:unsafe extern "C" fn(Handle,*const PsPad)->i32,
        pin:unsafe extern "C" fn(Handle,*const i8)->i32,
        recover:unsafe extern "C" fn(Handle),
        presented:unsafe extern "C" fn(Handle),
    }
    impl Drop for Api {fn drop(&mut self){unsafe{FreeLibrary(self.module);}}}
    impl Api {
        fn load()->Result<Self> {
            let path=std::env::current_exe()?.with_file_name("xsp_ps.dll");
            let wide:Vec<u16>=path.as_os_str().encode_wide().chain(Some(0)).collect();
            // Do not search the working directory or PATH for protocol libraries.
            let module=unsafe{LoadLibraryExW(wide.as_ptr(),ptr::null_mut(),LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR|LOAD_LIBRARY_SEARCH_SYSTEM32)};
            if module.is_null(){bail!("无法加载 PS 组件：{}。请将 xsp_ps.dll 和随附运行库放在程序旁。",std::io::Error::last_os_error());}
            // A guard unloads the module if a symbol or ABI check fails.
            struct Guard(HMODULE);impl Drop for Guard{fn drop(&mut self){unsafe{FreeLibrary(self.0);}}}
            let guard=Guard(module);
            macro_rules! symbol {($s:literal,$t:ty)=>{{let p=unsafe{GetProcAddress(module,concat!($s,"\0").as_ptr())}.ok_or_else(||anyhow::anyhow!("PS 组件接口缺失：{}",$s))?;unsafe{std::mem::transmute::<unsafe extern "system" fn()->isize,$t>(p)}}};}
            let abi=symbol!("xsp_ps_abi",unsafe extern "C" fn()->u32);
            if unsafe{abi()}!=1 {bail!("PS 组件版本不匹配，请使用同一测试包内的程序和组件。");}
            let api=Self {module,
                create:symbol!("xsp_ps_create",unsafe extern "C" fn(*const Callbacks,*const u8,usize,*const i8)->Handle),
                destroy:symbol!("xsp_ps_destroy",unsafe extern "C" fn(Handle)),cancel:symbol!("xsp_ps_cancel",unsafe extern "C" fn(Handle)),
                reset_cancel:symbol!("xsp_ps_reset_cancel",unsafe extern "C" fn(Handle)),
                login:symbol!("xsp_ps_login",unsafe extern "C" fn(Handle,*const i8)->i32),logout:symbol!("xsp_ps_logout",unsafe extern "C" fn(Handle)->i32),
                hosts:symbol!("xsp_ps_account_hosts",unsafe extern "C" fn(Handle,u32)->i32),pair:symbol!("xsp_ps_pair",unsafe extern "C" fn(Handle,*const i8,u32,*const i8)->i32),
                start:symbol!("xsp_ps_start",unsafe extern "C" fn(Handle,*const i8,*const i8,u32)->i32),stop:symbol!("xsp_ps_stop",unsafe extern "C" fn(Handle)),
                send:symbol!("xsp_ps_send",unsafe extern "C" fn(Handle,*const PsPad)->i32),pin:symbol!("xsp_ps_login_pin",unsafe extern "C" fn(Handle,*const i8)->i32),recover:symbol!("xsp_ps_recover_video",unsafe extern "C" fn(Handle)),
                presented:symbol!("xsp_ps_video_presented",unsafe extern "C" fn(Handle)),
            };std::mem::forget(guard);Ok(api)
        }
    }
    #[derive(Clone,Copy)]
    pub(super) struct Cancellation {pub engine:usize,pub call:unsafe extern "C" fn(Handle),pub reset:unsafe extern "C" fn(Handle)}
    struct AudioPacket {data:Vec<u8>,channels:u32,raw:bool,frame_size:u32}
    struct Media {
        shared:Arc<Shared>,
        video:mpsc::SyncSender<VideoIn>,
        audio:mpsc::SyncSender<AudioPacket>,
        video_lost:bool,
    }
    struct Context {state:Arc<Mutex<State>>,media:Mutex<Option<Media>>,file:PathBuf,repaint:Repaint}
    fn update(context:&Context,f:impl FnOnce(&mut State)){f(&mut context.state.lock().unwrap());(context.repaint)();}
    unsafe fn bytes<'a>(p:*const u8,n:usize)->&'a[u8] {if n==0{&[]}else{std::slice::from_raw_parts(p,n)}}
    unsafe fn text(p:*const u8,n:usize)->String {String::from_utf8_lossy(bytes(p,n)).into_owned()}
    fn boundary(f:impl FnOnce()->i32)->i32 {std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(0)}
    unsafe extern "C" fn event(user:Handle,kind:u32,code:i32,a:*const u8,an:usize,b:*const u8,bn:usize){let _=boundary(||{
        let c=&*(user as *const Context);let a=text(a,an);let b=text(b,bn);
        match kind {
            1=>update(c,|s|s.detail=a),
            2=>update(c,|s|s.error=Some(a)),
            3=>update(c,|s|s.account=if code==1{Some(a)}else{None}),
            4=>update(c,|s|s.approval=if a.is_empty(){None}else{Some((a,b))}),
            5=>{if let Some(m)=c.media.lock().unwrap().as_ref(){match code{0=>m.shared.set(Phase::Connecting,"正在连接 PS 主机…"),1=>m.shared.set(Phase::Connected,"PS 串流已建立"),_=>{}}}update(c,|s|s.streaming=code<2);},
            6=>{if let Some(m)=c.media.lock().unwrap().as_ref(){if code!=0{m.shared.fail(a.clone());}else{m.shared.set(Phase::Ended,&a);}m.shared.stop();}update(c,|s|{s.streaming=false;s.login_pin_needed=false;s.detail=a;});},
            7=>update(c,|s|{s.login_pin_needed=true;if code!=0{s.error=Some("主机登录密码不正确，请重新输入 4 位密码。".into());}}),
            8=>update(c,|s|{match serde_json::from_str(&a){Ok(hosts)=>s.account_hosts=hosts,Err(_)=>s.error=Some("无法读取 PSN 主机列表。".into())}}),
            9=>update(c,|s|{match serde_json::from_str(&a){Ok(hosts)=>s.paired=hosts,Err(_)=>s.error=Some("无法读取 PS 配对列表。".into())}}),
            10=>update(c,|s|s.last_paired=Some(a)),
            11=>{let detail=match code{0=>"正在寻找 PS 主机…",1=>"正在确认 PSN 会话…",3=>"正在配对…",4=>"正在连接主机…",6=>"正在请求 PS 串流会话…",7=>"正在建立控制连接…",8=>"正在协商网络参数…",9=>"正在启动 PS 音视频…",_=>"正在连接 PS 主机…"};if let Some(m)=c.media.lock().unwrap().as_ref(){m.shared.set(Phase::Connecting,detail);}update(c,|s|s.detail=detail.into());},
            12=>{if code!=0{update(c,|s|s.error=Some("主机当前画面禁止通过远程游玩显示。".into()));}},
            _=>{}
        }1
    });}
    unsafe extern "C" fn save(user:Handle,data:*const u8,n:usize)->i32 {boundary(||{
        if n>4*1024*1024{return 0;}let c=&*(user as *const Context);
        match save_protected(&c.file,bytes(data,n)){Ok(())=>1,Err(_)=>{update(c,|s|s.error=Some("PS 凭证加密保存失败，请检查电脑绑定信息和配置目录权限。".into()));0}}
    })}
    fn save_protected(path:&std::path::Path,plain:&[u8])->Result<()> {
        use std::io::Write;
        let cipher=crate::credential_store::protect(plain)?;
        let dir=path.parent().ok_or_else(||anyhow::anyhow!("missing credential directory"))?;std::fs::create_dir_all(dir)?;
        let temp=dir.join(format!(".ps-{}.tmp",uuid::Uuid::new_v4()));
        let result=(||->Result<()>{let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;f.write_all(&cipher)?;f.sync_all()?;drop(f);
            let from:Vec<u16>=temp.as_os_str().encode_wide().chain(Some(0)).collect();let to:Vec<u16>=path.as_os_str().encode_wide().chain(Some(0)).collect();
            use windows_sys::Win32::Storage::FileSystem::{MoveFileExW,MOVEFILE_REPLACE_EXISTING,MOVEFILE_WRITE_THROUGH};
            if unsafe{MoveFileExW(from.as_ptr(),to.as_ptr(),MOVEFILE_REPLACE_EXISTING|MOVEFILE_WRITE_THROUGH)}==0 {return Err(std::io::Error::last_os_error().into());}Ok(())})();
        if result.is_err(){let _=std::fs::remove_file(temp);}result
    }
    unsafe extern "C" fn video(user:Handle,h:*const u8,hn:usize,f:*const u8,fn_:usize,flags:u32)->i32 {boundary(||{
        if hn>1024*1024||fn_>8*1024*1024{return 0;}let c=&*(user as *const Context);let mut media=c.media.lock().unwrap();let Some(m)=media.as_mut()else{return 0;};
        if m.shared.stopped(){return 0;}
        if flags&1!=0 {m.video_lost=true;return 1;}
        if m.shared.video_off.load(Ordering::Relaxed){m.video_lost=true;return 1;}
        if m.video_lost {if m.video.try_send(VideoIn::Lost).is_err(){return 0;}m.video_lost=false;}
        let mut unit=Vec::with_capacity(hn+fn_);unit.extend_from_slice(bytes(h,hn));unit.extend_from_slice(bytes(f,fn_));
        if unit.is_empty(){return 1;}
        let input=if flags&2!=0{VideoIn::HiddenUnit(unit)}else{VideoIn::Unit(unit)};
        if m.video.try_send(input).is_err(){m.video_lost=true;return 0;}
        m.shared.video_packets.fetch_add(1,Ordering::Relaxed);1
    })}
    unsafe extern "C" fn audio(user:Handle,p:*const u8,n:usize,channels:u32,rate:u32,raw:u32,frame_size:u32)->i32 {boundary(||{
        if n>256*1024||rate!=48000||!(1..=2).contains(&channels){return 0;}
        let c=&*(user as *const Context);let media=c.media.lock().unwrap();let Some(m)=media.as_ref()else{return 0;};
        if m.shared.stopped(){return 0;}
        m.audio.try_send(AudioPacket{data:bytes(p,n).to_vec(),channels,raw:raw!=0,frame_size}).is_ok() as i32
    })}
    fn open_media(context:&Context,shared:Arc<Shared>) {
        let video=crate::video::spawn_unit_decoder(shared.clone(),context.repaint.clone());
        let (audio,rx)=mpsc::sync_channel::<AudioPacket>(16);let output=shared.clone();
        std::thread::spawn(move ||{
            let mut out=match crate::audio::AudioOut::new(output.clone()){Ok(v)=>v,Err(e)=>{log::warn!("PS audio decoder unavailable: {e}");return;}};
            while !output.stopped(){match rx.recv_timeout(Duration::from_millis(25)){
                Ok(p)=>if p.raw{out.pcm16(&p.data,p.channels as usize);}else if p.data.is_empty(){out.conceal_samples(p.frame_size as usize);}else{out.packet(&p.data);},
                Err(mpsc::RecvTimeoutError::Timeout)=>{},Err(_)=>break,
            }}
        });
        *context.media.lock().unwrap()=Some(Media{shared,video,audio,video_lost:false});
    }
    fn clear_media(context:&Context){if let Some(m)=context.media.lock().unwrap().take(){m.shared.stop();}}

    pub(super) fn run(directory:PathBuf,repaint:Repaint,rx:mpsc::Receiver<Command>,state:Arc<Mutex<State>>,cancel:Arc<Mutex<Option<Cancellation>>>,presented:Arc<std::sync::atomic::AtomicU64>) {
        let context=Box::new(Context{state:state.clone(),media:Mutex::new(None),file:directory.join("ps-credentials.bin"),repaint});
        let result=(||->Result<()>{
            let api=Api::load()?;
            let mut plain=match std::fs::read(&context.file){Ok(cipher)=>match crate::credential_store::unprotect(&cipher){Ok(v)=>v,Err(_)=>{update(&context,|s|s.error=Some("这份 PS 凭证无法在当前用户或电脑上解密，请重新登录并配对。新凭证保存后会替换旧文件。".into()));Vec::new()}},Err(e)if e.kind()==std::io::ErrorKind::NotFound=>Vec::new(),Err(e)=>return Err(e.into())};
            let cb=Callbacks{abi:1,size:std::mem::size_of::<Callbacks>() as u32,user:(&*context as *const Context).cast_mut().cast(),event,save,video,audio};
            let cache=CString::new(directory.join("ps-cache").to_string_lossy().as_bytes())?;
            let mut engine=unsafe{(api.create)(&cb,plain.as_ptr(),plain.len(),cache.as_ptr())};
            if engine.is_null() && !plain.is_empty() {
                // Preserve the unreadable encrypted file until a new login is
                // successfully saved; still allow the user to recover in-app.
                engine=unsafe{(api.create)(&cb,ptr::null(),0,cache.as_ptr())};
                update(&context,|s|s.error=Some("保存的 PS 凭证或配对数据无法读取，请重新登录和配对；新凭证保存后会替换旧文件。".into()));
            }
            // Decrypted temporary bytes never outlive initialization.
            for b in &mut plain{unsafe{std::ptr::write_volatile(b,0);}}
            if engine.is_null(){bail!("PS 组件初始化失败，请检查凭证文件或测试包中的运行库。");}
            struct EngineGuard<'a>{api:&'a Api,engine:Handle,cancel:Arc<Mutex<Option<Cancellation>>>}
            impl Drop for EngineGuard<'_>{fn drop(&mut self){*self.cancel.lock().unwrap()=None;unsafe{(self.api.destroy)(self.engine);}}}
            let _guard=EngineGuard{api:&api,engine,cancel:cancel.clone()};
            *cancel.lock().unwrap()=Some(Cancellation{engine:engine as usize,call:api.cancel,reset:api.reset_cancel});
            update(&context,|s|{s.ready=true;s.busy=false;s.detail=if s.account.is_some(){"已恢复 PSN 登录与配对信息。".into()}else{"请先登录 PSN，再与主机配对。".into()};});
            let mut active:Option<Arc<Shared>>=None;let mut next_input=Instant::now();let mut last_presented=0;
            loop {
                if active.as_ref().is_some_and(|s|s.stopped()) {unsafe{(api.stop)(engine);}active=None;clear_media(&context);update(&context,|s|{s.streaming=false;s.login_pin_needed=false;});}
                let wait=if active.is_some(){next_input.saturating_duration_since(Instant::now()).min(Duration::from_millis(8))}else{Duration::from_millis(50)};
                match rx.recv_timeout(wait){
                    Ok(Command::Shutdown)=>break,
                    Ok(command)=>{
                        let mut starting=None;
                        let success=unsafe{match command {
                            Command::Login=>{let uuid=CString::new(uuid::Uuid::new_v4().to_string())?;(api.login)(engine,uuid.as_ptr())},
                            Command::Logout=>(api.logout)(engine),Command::AccountHosts(g)=>(api.hosts)(engine,g),
                            Command::Pair(a,g,p)=>{let a=CString::new(a)?;let p=CString::new(p)?;(api.pair)(engine,a.as_ptr(),g,p.as_ptr())},
                            Command::Start(id,a,b,shared)=>{
                                if active.as_ref().is_some_and(|s|s.stopped()){(api.stop)(engine);active=None;clear_media(&context);}
                                if active.is_some(){shared.fail("请先结束当前 PS 会话。".into());shared.stop();update(&context,|s|{s.error=Some("请先结束当前 PS 会话。".into());s.busy=false;});continue;}
                                last_presented=presented.load(Ordering::Relaxed);
                                let id=CString::new(id)?;let a=CString::new(a)?;open_media(&context,shared.clone());starting=Some(shared.clone());
                                let result=(api.start)(engine,id.as_ptr(),a.as_ptr(),b);
                                if result!=0{active=Some(shared);next_input=Instant::now();}result
                            },
                            Command::LoginPin(pin)=>{let pin=CString::new(pin)?;let result=(api.pin)(engine,pin.as_ptr());if result!=0{update(&context,|s|s.login_pin_needed=false);}result},
                            Command::Shutdown=>unreachable!(),
                        }};
                        if success==0 {if let Some(shared)=starting{let error=state.lock().unwrap().error.clone().unwrap_or_else(||"PS 串流未能发起。".into());shared.fail(error);shared.stop();clear_media(&context);}}
                        update(&context,|s|{s.busy=false;s.approval=None;});
                    },
                    Err(mpsc::RecvTimeoutError::Disconnected)=>break,
                    Err(mpsc::RecvTimeoutError::Timeout)=>{},
                }
                if let Some(shared)=active.as_ref(){
                    let shown=presented.load(Ordering::Relaxed);
                    if shown!=last_presented{unsafe{(api.presented)(engine);}last_presented=shown;}
                    if shared.take_keyframe_request(){unsafe{(api.recover)(engine);}}
                    if Instant::now()>=next_input {
                        let hz=shared.input_hz.load(Ordering::Relaxed).clamp(30,1000);next_input=Instant::now()+Duration::from_secs_f64(1./hz as f64);
                        if shared.status().phase==Phase::Connected {let (frame,timing)=shared.prepare_frame();let pad=ps_pad(frame);if unsafe{(api.send)(engine,&pad)}!=0{shared.handoff(timing);shared.frames_sent.fetch_add(1,Ordering::Relaxed);}}
                    }
                }
            }
            unsafe{(api.stop)(engine);}clear_media(&context);Ok(())
        })();
        clear_media(&context);
        if let Err(error)=result{update(&context,|s|{s.ready=false;s.busy=false;s.error=Some(error.to_string());});}
    }
}
