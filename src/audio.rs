//! WASAPI 공유 모드(다른 앱과 스피커 함께 사용). 가능한 장치는 IAudioClient3 최소 주기로 열어 지연을 줄인다.
//! Windows 설정·다른 앱 음량은 건드리지 않는다. 엔진을 멈추면 스트림만 닫힌다.
use crate::dsp::{Chain, Controls};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;

#[derive(Clone, PartialEq)]
pub struct Device { pub id: String, pub name: String }

pub fn com_init() { unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); } }

fn enumerator() -> windows::core::Result<IMMDeviceEnumerator> { unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } }

fn dev_id(d: &IMMDevice) -> String {
    unsafe { d.GetId().map(|p| { let s = p.to_string().unwrap_or_default(); CoTaskMemFree(Some(p.0 as *const _)); s }).unwrap_or_default() }
}
fn dev_name(d: &IMMDevice) -> String {
    unsafe { d.OpenPropertyStore(STGM_READ).and_then(|s| s.GetValue(&PKEY_Device_FriendlyName)).map(|v| v.to_string()).unwrap_or_default() }
}

/// 활성 장치 목록 (capture=true: 마이크)
pub fn list(capture: bool) -> Vec<Device> {
    com_init();
    let Ok(en) = enumerator() else { return vec![] };
    unsafe {
        let Ok(col) = en.EnumAudioEndpoints(if capture { eCapture } else { eRender }, DEVICE_STATE_ACTIVE) else { return vec![] };
        (0..col.GetCount().unwrap_or(0)).filter_map(|i| col.Item(i).ok()).map(|d| Device { id: dev_id(&d), name: dev_name(&d) }).collect()
    }
}

fn explain(e: &windows::core::Error, what: &str) -> String {
    let c = e.code();
    let why = if c == AUDCLNT_E_DEVICE_INVALIDATED { "장치 연결이 끊겼습니다. 다시 연결한 뒤 '켜기'를 누르세요." }
        else if c == E_ACCESSDENIED { "Windows가 마이크 사용을 막고 있습니다. 설정 > 개인 정보 및 보안 > 마이크에서 '데스크톱 앱이 마이크에 액세스하도록 허용'을 켜세요." }
        else if c == AUDCLNT_E_DEVICE_IN_USE { "다른 프로그램이 이 장치를 독점 사용 중입니다. 그 프로그램을 닫아 주세요." }
        else { "다른 장치를 골라 보세요." };
    format!("{what} 실패: {why} (0x{:08X})", c.0 as u32)
}

fn find(en: &IMMDeviceEnumerator, id: &str, capture: bool) -> Result<IMMDevice, String> {
    unsafe {
        if id.is_empty() {
            en.GetDefaultAudioEndpoint(if capture { eCapture } else { eRender }, eConsole)
                .map_err(|_| if capture { "마이크(입력 장치)가 없습니다. 무선 마이크 수신기나 마이크를 연결하세요.".to_string() } else { "스피커(출력 장치)가 없습니다.".to_string() })
        } else {
            let w: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
            en.GetDevice(PCWSTR(w.as_ptr())).map_err(|_| "선택한 장치를 찾을 수 없습니다. 다시 선택하세요.".to_string())
        }
    }
}

struct Stream { client: IAudioClient, event: HANDLE, ch: usize, rate: u32, buffer: u32, period: u32 }
impl Drop for Stream {
    fn drop(&mut self) { unsafe { let _ = self.client.Stop(); let _ = CloseHandle(self.event); } }
}

fn float_fmt(ch: u16, rate: u32) -> WAVEFORMATEXTENSIBLE {
    let mut f = WAVEFORMATEXTENSIBLE::default();
    f.Format.wFormatTag = WAVE_FORMAT_EXTENSIBLE as u16;
    f.Format.nChannels = ch;
    f.Format.nSamplesPerSec = rate;
    f.Format.wBitsPerSample = 32;
    f.Format.nBlockAlign = ch * 4;
    f.Format.nAvgBytesPerSec = rate * ch as u32 * 4;
    f.Format.cbSize = 22;
    f.Samples.wValidBitsPerSample = 32;
    f.dwChannelMask = match ch { 1 => 0x4, 2 => 0x3, _ => 0 };
    f.SubFormat = KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
    f
}

/// 1) 장치 형식이 float이고 원하는 샘플레이트면 IAudioClient3 최소 주기(저지연)
/// 2) 아니면 표준 공유 모드 + Windows 자동 변환(지연 조금 증가)
fn open(dev: &IMMDevice, want_rate: Option<u32>, what: &str) -> Result<Stream, String> {
    unsafe {
        let mut done: Option<(IAudioClient, u32, usize, u32)> = None;
        if let Ok(c3) = dev.Activate::<IAudioClient3>(CLSCTX_ALL, None) {
            if let Ok(mix) = c3.GetMixFormat() {
                let f = &*mix;
                let tag = f.wFormatTag as u32;
                let is_float = f.wBitsPerSample == 32 && (tag == WAVE_FORMAT_IEEE_FLOAT || (tag == WAVE_FORMAT_EXTENSIBLE && { let e = &*(mix as *const WAVEFORMATEXTENSIBLE); let s = e.SubFormat; s == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT }));
                let (rate, ch) = (f.nSamplesPerSec, f.nChannels as usize);
                if is_float && want_rate.map_or(true, |r| r == rate) {
                    let (mut d, mut fu, mut mn, mut mx) = (0, 0, 0, 0);
                    if c3.GetSharedModeEnginePeriod(mix, &mut d, &mut fu, &mut mn, &mut mx).is_ok()
                        && c3.InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, mn, mix, None).is_ok() {
                        done = Some((c3.cast().map_err(|e| e.to_string())?, rate, ch, mn));
                    }
                }
                CoTaskMemFree(Some(mix as *const _));
            }
        }
        if done.is_none() {
            let c: IAudioClient = dev.Activate(CLSCTX_ALL, None).map_err(|e| explain(&e, what))?;
            let mix = c.GetMixFormat().map_err(|e| explain(&e, what))?;
            let (rate, ch) = (want_rate.unwrap_or((*mix).nSamplesPerSec), (*mix).nChannels);
            CoTaskMemFree(Some(mix as *const _));
            let fmt = float_fmt(ch, rate);
            c.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 0, 0, &fmt.Format, None)
                .map_err(|e| explain(&e, what))?;
            let mut per = 0i64;
            let _ = c.GetDevicePeriod(Some(&mut per), None);
            done = Some((c, rate, ch as usize, ((per as f64 / 1e7) * rate as f64) as u32));
        }
        let (client, rate, ch, period) = done.unwrap();
        let event = CreateEventW(None, false, false, None).map_err(|e| e.to_string())?;
        client.SetEventHandle(event).map_err(|e| explain(&e, what))?;
        let buffer = client.GetBufferSize().map_err(|e| explain(&e, what))?;
        Ok(Stream { client, event, ch, rate, buffer, period: period.max(32) })
    }
}

/// UI ↔ 오디오 스레드 공유 상태(락 없는 원자값)
#[derive(Default)]
pub struct Shared {
    pub on: AtomicBool,
    pub volume: AtomicU32,
    pub echo: AtomicU32,
    pub reverb: AtomicU32,
    pub level: AtomicU32,
    pub stop: AtomicBool,
}
fn ld(a: &AtomicU32) -> f32 { f32::from_bits(a.load(Relaxed)) }
pub fn st(a: &AtomicU32, v: f32) { a.store(v.to_bits(), Relaxed) }
pub fn get(a: &AtomicU32) -> f32 { ld(a) }

pub struct Info { pub mic: String, pub out: String, pub latency_ms: f32 }

pub struct Engine {
    thread: Option<std::thread::JoinHandle<()>>,
    pub shared: Arc<Shared>,
    pub info: Arc<Mutex<Option<Info>>>,
    pub error: Arc<Mutex<Option<String>>>,
}

impl Engine {
    pub fn start(mic_id: String, out_id: String, shared: Arc<Shared>) -> Engine {
        shared.stop.store(false, Relaxed);
        let info = Arc::new(Mutex::new(None));
        let error = Arc::new(Mutex::new(None));
        let (s, i, e) = (shared.clone(), info.clone(), error.clone());
        let thread = std::thread::Builder::new().name("audio".into()).spawn(move || {
            com_init();
            if let Err(msg) = run(&mic_id, &out_id, &s, &i) { *e.lock().unwrap() = Some(msg); }
            *i.lock().unwrap() = None;
        }).expect("audio thread");
        Engine { thread: Some(thread), shared, info, error }
    }
    pub fn running(&self) -> bool { self.thread.as_ref().map_or(false, |t| !t.is_finished()) }
    pub fn stop(&mut self) {
        self.shared.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() { let _ = t.join(); }
    }
}
impl Drop for Engine { fn drop(&mut self) { self.stop(); } }

fn run(mic_id: &str, out_id: &str, sh: &Shared, info: &Mutex<Option<Info>>) -> Result<(), String> {
    // 오디오 전용 높은 우선순위(MMCSS). 실패해도 동작은 함
    let mut idx = 0u32;
    let mm = unsafe { AvSetMmThreadCharacteristicsW(windows::core::w!("Pro Audio"), &mut idx).ok() };
    let en = enumerator().map_err(|e| e.to_string())?;
    let out_dev = find(&en, out_id, false)?;
    let mic_dev = find(&en, mic_id, true)?;
    let out = open(&out_dev, None, "스피커 열기")?;
    let sr = out.rate;
    let mut mic = open(&mic_dev, None, "마이크 열기")?;
    if mic.rate != sr { drop(mic); mic = open(&mic_dev, Some(sr), "마이크 열기")?; }
    let render: IAudioRenderClient = unsafe { out.client.GetService() }.map_err(|e| explain(&e, "스피커"))?;
    let capture: IAudioCaptureClient = unsafe { mic.client.GetService() }.map_err(|e| explain(&e, "마이크"))?;

    // 출력 큐 = 출력 주기 2개, 입력 버퍼 목표 = 입력 주기 + 여유
    let queue = (out.period * 2).min(out.buffer);
    let target = (mic.period + out.period / 2 + 48) as usize;
    let cap = sr as usize; // 1초 링버퍼
    let mut ring = vec![0.0f32; cap];
    let (mut w, mut r) = (0usize, 0usize); // 누적 쓰기/읽기 위치(프레임)
    let mut primed = false;
    let n = out.buffer as usize;
    let (mut mono, mut l, mut rr) = (vec![0.0f32; n], vec![0.0f32; n], vec![0.0f32; n]);
    let mut chain = Chain::new(sr as f32);
    *info.lock().unwrap() = Some(Info {
        mic: dev_name(&mic_dev), out: dev_name(&out_dev),
        latency_ms: (mic.period as f32 + target as f32 + queue as f32) / sr as f32 * 1000.0,
    });

    unsafe {
        let p = render.GetBuffer(queue).map_err(|e| explain(&e, "스피커"))?;
        std::ptr::write_bytes(p, 0, queue as usize * out.ch * 4);
        render.ReleaseBuffer(queue, 0).map_err(|e| explain(&e, "스피커"))?;
        out.client.Start().map_err(|e| explain(&e, "스피커 시작"))?;
        mic.client.Start().map_err(|e| explain(&e, "마이크 시작"))?;
    }
    let handles = [out.event, mic.event];
    let mut stopping = 0u32;
    loop {
        unsafe { WaitForMultipleObjects(&handles, false, 200); }
        if sh.stop.load(Relaxed) {
            // 끌 때 소리를 서서히 줄인 뒤 닫는다(팝 노이즈 방지)
            stopping += 1;
            if stopping > 20 { break; }
        }
        // 마이크 → 링버퍼(첫 채널 또는 L+R 평균)
        loop {
            let pk = unsafe { capture.GetNextPacketSize() }.map_err(|e| explain(&e, "마이크"))?;
            if pk == 0 { break; }
            let (mut d, mut fr, mut fl) = (std::ptr::null_mut(), 0u32, 0u32);
            unsafe { capture.GetBuffer(&mut d, &mut fr, &mut fl, None, None) }.map_err(|e| explain(&e, "마이크"))?;
            let silent = fl & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || d.is_null();
            let s = if silent { &[][..] } else { unsafe { std::slice::from_raw_parts(d as *const f32, fr as usize * mic.ch) } };
            for f in 0..fr as usize {
                ring[w % cap] = if silent { 0.0 } else if mic.ch == 1 { s[f] } else { 0.5 * (s[f * mic.ch] + s[f * mic.ch + 1]) };
                w += 1;
            }
            unsafe { capture.ReleaseBuffer(fr) }.map_err(|e| explain(&e, "마이크"))?;
        }
        // 렌더
        let pad = unsafe { out.client.GetCurrentPadding() }.map_err(|e| explain(&e, "스피커"))?;
        let frames = queue.saturating_sub(pad) as usize;
        if frames == 0 { continue; }
        // 입력/출력 장치 클럭 차이 보정: 쌓이면 건너뛰고, 모자라면 무음으로 기다림
        let fill = w - r;
        if !primed && fill >= target + frames { primed = true; r = w - target - frames; }
        if primed && fill > target * 3 + frames + 480 { r = w - target - frames; }
        for i in 0..frames {
            mono[i] = if primed && r < w { let v = ring[r % cap]; r += 1; v } else { primed = false; 0.0 };
        }
        let c = Controls { on: sh.on.load(Relaxed) && !sh.stop.load(Relaxed), volume: ld(&sh.volume), echo: ld(&sh.echo), reverb: ld(&sh.reverb) };
        let peak = chain.process(&mono[..frames], &mut l[..frames], &mut rr[..frames], c);
        let old = ld(&sh.level);
        if peak > old { st(&sh.level, peak); }
        unsafe {
            let p = render.GetBuffer(frames as u32).map_err(|e| explain(&e, "스피커"))? as *mut f32;
            let o = std::slice::from_raw_parts_mut(p, frames * out.ch);
            for i in 0..frames {
                match out.ch {
                    1 => o[i] = 0.5 * (l[i] + rr[i]),
                    ch => { o[i * ch] = l[i]; o[i * ch + 1] = rr[i]; for k in 2..ch { o[i * ch + k] = 0.0; } }
                }
            }
            render.ReleaseBuffer(frames as u32, 0).map_err(|e| explain(&e, "스피커"))?;
        }
    }
    if let Some(h) = mm { unsafe { let _ = AvRevertMmThreadCharacteristics(h); } }
    Ok(())
}
