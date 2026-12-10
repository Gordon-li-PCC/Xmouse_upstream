use std::{path::{Path,PathBuf},collections::{BTreeMap,BTreeSet}};
use crate::profile::Profile;
pub(super) fn profile_keys(p:&Profile)->BTreeSet<String>{
    p.layers.iter().flat_map(|l|l.bindings.iter().map(|b|b.input.clone())).chain(p.layer_shortcuts.iter().map(|s|s.input.clone())).filter(|k|fkey(k)).collect()
}
fn fkey(s:&str)->bool{s.strip_prefix('F').and_then(|v|v.parse::<u8>().ok()).is_some_and(|v|(1..=12).contains(&v))}
pub(super) fn scan(profile:BTreeSet<String>)->Vec<String>{
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey,UnregisterHotKey};
    let mut own=profile.clone();for s in ["F6","F7","F8","F11"]{own.insert(s.into());}
    let mut notes=vec![];
    for k in &profile{if matches!(k.as_str(),"F6"|"F7"|"F8"|"F11"){notes.push(format!("{k}：配置绑定与 X流柄快捷键重叠"));}}
    for n in 1..=12{let k=format!("F{n}");if !own.contains(&k){continue}
        if n==12{notes.push("F12：系统调试保留键".into());continue;}
        unsafe{if RegisterHotKey(std::ptr::null_mut(),0x223,0,0x6f+n)!=0{UnregisterHotKey(std::ptr::null_mut(),0x223);}else{
            notes.push(if std::io::Error::last_os_error().raw_os_error()==Some(1409){format!("{k}：已被注册，归属未知")}else{format!("{k}：系统占用未确认")});
        }}
    }
    let path=find();
    let shortcuts=path.as_deref().and_then(read);
    match shortcuts{Some(map)=>{let mut hits=0;
        for (action,key) in map {let k=key.to_ascii_uppercase();if own.contains(&k){notes.push(format!("{k}：与 Veyra 的「{action}」重复，请在 Veyra 修改"));hits+=1;}}
        if hits==0{notes.push("Veyra 已保存的快捷键：未发现重复".into());}
        notes.push("Veyra 未保存的默认键及其他软件的局部热键：未确认".into());}
        None=>notes.push("未读到 Veyra 配置。其他软件在窗口内处理的快捷键无法统一检测。".into())}
    notes
}
pub(super) fn read(p:&Path)->Option<BTreeMap<String,String>>{
    if std::fs::metadata(p).ok()?.len()>4_194_304{return None}
    let s=std::fs::read_to_string(p).ok()?;let v:serde_json::Value=serde_json::from_str(s.trim_start_matches('\u{feff}')).ok()?;
    let map=v.get("shortcuts")?.as_object()?;Some(map.iter().filter_map(|(k,v)|Some((if k=="record"{"录制".into()}else{k.clone()},v.as_str()?.trim().to_string()))).collect())
}
fn find()->Option<PathBuf>{
    use windows_sys::Win32::{Foundation::CloseHandle,System::Threading::{OpenProcess,PROCESS_QUERY_LIMITED_INFORMATION,QueryFullProcessImageNameW}};
    let (pid,_)=crate::native_input::veyra_window()?;let mut buf=[0u16;32768];let mut len=buf.len() as u32;
    unsafe{let h=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,0,pid);if h.is_null(){return None}let ok=QueryFullProcessImageNameW(h,0,buf.as_mut_ptr(),&mut len);CloseHandle(h);if ok==0{return None}}
    let exe=PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
    for parent in exe.ancestors().skip(1).take(3){
        let root=parent.join("runtime_local");if let Ok(dirs)=std::fs::read_dir(root){
            let mut files=dirs.flatten().filter(|d|d.file_name().to_string_lossy().starts_with("user-data-")).map(|d|d.path().join("qml-preferences.v1.json")).filter(|p|p.is_file()).collect::<Vec<_>>();
            files.sort_by_key(|p|p.metadata().ok().and_then(|m|m.modified().ok()));if let Some(p)=files.pop(){return Some(p)}
        }
    }None
}
