//! Playback uses a separate worker; neither UI paint nor the input hook opens audio files.
use std::{fs,path::Path,sync::{OnceLock,mpsc::{sync_channel,SyncSender}}};
use super::Prefs;
enum Msg { Configure(bool,u8,[Option<Vec<u8>>;2]), Play(bool,bool) }
static AUDIO: OnceLock<SyncSender<Msg>>=OnceLock::new();

fn pcm(data:&[u8], volume:u8)->Result<Vec<u8>,String>{
    if data.len()<44 || data.len()>4_194_304 || &data[..4]!=b"RIFF" || &data[8..12]!=b"WAVE" {return Err("请选择 4 MB 以内的 PCM WAV。".into());}
    let mut at=12; let mut fmt=None; let mut samples=None;
    while at+8<=data.len() {
        let n=u32::from_le_bytes(data[at+4..at+8].try_into().unwrap()) as usize;
        let body=data.get(at+8..at+8+n).ok_or("WAV 数据不完整")?;
        match &data[at..at+4] { b"fmt " if n>=16=>fmt=Some(body), b"data"=>samples=Some(body), _=>{} }
        at+=8+n+(n&1);
    }
    let f=fmt.ok_or("WAV 缺少格式信息")?; let raw=samples.ok_or("WAV 缺少声音数据")?;
    let u16at=|n:usize|u16::from_le_bytes([f[n],f[n+1]]);
    let (tag,ch,bits)=(u16at(0),u16at(2),u16at(14));
    let rate=u32::from_le_bytes(f[4..8].try_into().unwrap());
    if !(1..=2).contains(&ch)||!(8000..=192000).contains(&rate)||!matches!((tag,bits),(1,8|16|24|32)|(3,32)){return Err("请选择单声道或立体声的 PCM WAV（8–32 位）。".into());}
    let step=bits as usize/8;
    if raw.is_empty()||raw.len()%(ch as usize*step)!=0||raw.len()/step>rate as usize*ch as usize*10{return Err("提示音须为 10 秒以内的完整 WAV。".into());}
    let values=raw.chunks_exact(step).map(|s|{
        let v=match (tag,bits) {(1,8)=>(s[0] as f32-128.)/128.,(1,16)=>i16::from_le_bytes(s.try_into().unwrap()) as f32/32768.,
            (1,24)=>i32::from_le_bytes([0,s[0],s[1],s[2]]) as f32/2147483648.,(1,32)=>i32::from_le_bytes(s.try_into().unwrap()) as f32/2147483648.,
            _=>f32::from_le_bytes(s.try_into().unwrap())};
        (v.clamp(-1.,1.)*32767.*volume.min(100) as f32/100.) as i16
    }).collect::<Vec<_>>();Ok(wave(ch,rate,&values))
}
fn wave(ch:u16,rate:u32,v:&[i16])->Vec<u8>{
    let n=(v.len()*2) as u32; let mut o=b"RIFF".to_vec();o.extend((36+n).to_le_bytes());o.extend(b"WAVEfmt ");o.extend(16u32.to_le_bytes());o.extend(1u16.to_le_bytes());o.extend(ch.to_le_bytes());o.extend(rate.to_le_bytes());o.extend((rate*ch as u32*2).to_le_bytes());o.extend((ch*2).to_le_bytes());o.extend(16u16.to_le_bytes());o.extend(b"data");o.extend(n.to_le_bytes());for s in v{o.extend(s.to_le_bytes());}o
}
fn tone(on:bool, volume:u8)->Vec<u8>{
    let samples=(0..5760).map(|i|{let j=i%2880;let freq=if (i<2880)==on{523.25}else{783.99};
        ((j as f32*std::f32::consts::TAU*freq/24000.).sin()*(j as f32/180.).min(1.)*(-4.*j as f32/2880.).exp()*8500.*volume as f32/100.) as i16}).collect::<Vec<_>>();wave(1,24000,&samples)
}
fn sender()->&'static SyncSender<Msg>{
    AUDIO.get_or_init(||{let (tx,rx)=sync_channel(32);std::thread::spawn(move||{let mut enabled=false;let mut clips=[tone(false,65),tone(true,65)];
        while let Ok(m)=rx.recv(){match m{Msg::Configure(e,v,custom)=>{enabled=e;for (i,b) in custom.into_iter().enumerate(){clips[i]=b.unwrap_or_else(||tone(i==1,v));}},
        Msg::Play(on,preview) if enabled||preview=>{#[link(name="winmm")]extern "system"{fn PlaySoundW(p:*const u16,h:usize,f:u32)->i32;}
            let ok=unsafe{PlaySoundW(clips[on as usize].as_ptr().cast(),0,0x4|0x2)}!=0;
            if !ok {log::warn!("映射提示音未能在 Windows 默认播放设备上播放");}
            log::debug!("mapping cue on={on} played={ok}");
        },_=>{}}}
    });tx})
}
pub(super) fn configure(p:&Prefs,dir:&Path,zh:bool){
    let custom=std::array::from_fn(|i|{p.wav[i].as_ref()?;let data=fs::read(dir.join(format!("cue-{i}.wav"))).ok()?;pcm(&data,p.volume).ok()});
    let _=sender().send(Msg::Configure(zh && p.sounds,p.volume,custom));
}
pub(crate) fn transition(on:bool){super::tray::state(if on{2}else{1});log::debug!("mapping enabled={on}");if let Some(tx)=AUDIO.get(){let _=tx.try_send(Msg::Play(on,false));}}
pub(super) fn preview(on:bool){let _=sender().try_send(Msg::Play(on,true));}
pub(super) fn memory(p:&Prefs,clips:&[Option<Vec<u8>>;2],zh:bool){
    let custom=std::array::from_fn(|i|pcm(clips[i].as_ref()?,p.volume).ok());
    let _=sender().send(Msg::Configure(zh&&p.sounds,p.volume,custom));
}
pub(super) fn import(path:&Path,to:&Path)->Result<String,String>{
    let (name,b)=read_clip(path)?;fs::write(to,b).map_err(|e|e.to_string())?;Ok(name)
}
pub(super) fn read_clip(path:&Path)->Result<(String,Vec<u8>),String>{
    if !path.extension().is_some_and(|s|s.eq_ignore_ascii_case("wav")) || fs::metadata(path).map_err(|e|e.to_string())?.len()>4194304{return Err("仅支持 4 MB 以内的 WAV。".into());}
    let b=fs::read(path).map_err(|e|e.to_string())?;pcm(&b,100)?;Ok((path.file_name().unwrap_or_default().to_string_lossy().into_owned(),b))
}
#[cfg(test)]mod tests{use super::*;#[test]fn clips_are_distinct_and_obey_volume(){let a=tone(true,100);assert_ne!(a,tone(false,100));assert!(pcm(&a,0).unwrap()[44..].iter().all(|v|*v==0));assert!(pcm(&a[..32],60).is_err());}}
