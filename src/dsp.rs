//! 마이크 처리: 저음 정리(고정 HPF 90 Hz) → 볼륨 → 원음 + 에코 + 리버브 → 리미터(-1 dBFS).
//! 오디오 스레드에서 실행되므로 process()에서는 메모리 할당을 하지 않는다.
use std::f32::consts::PI;

/// 1-pole 스무딩(볼륨을 바꿀 때 '틱' 소리 방지)
struct Smooth { cur: f32, k: f32 }
impl Smooth {
    fn new(v: f32, ms: f32, sr: f32) -> Self { Smooth { cur: v, k: 1.0 - (-1.0 / (ms * 0.001 * sr)).exp() } }
    #[inline]
    fn next(&mut self, target: f32) -> f32 { self.cur += (target - self.cur) * self.k; self.cur }
}

/// 2차 하이패스(RBJ). 마이크 핸들링 소음·웅웅거림을 줄여 하울링도 덜 나게 함
struct Hpf { b0: f32, b1: f32, b2: f32, a1: f32, a2: f32, z1: f32, z2: f32 }
impl Hpf {
    fn new(f: f32, sr: f32) -> Self {
        let w = 2.0 * PI * f / sr;
        let (s, c) = w.sin_cos();
        let al = s / (2.0 * 0.707);
        let a0 = 1.0 + al;
        Hpf { b0: (1.0 + c) / 2.0 / a0, b1: -(1.0 + c) / a0, b2: (1.0 + c) / 2.0 / a0, a1: -2.0 * c / a0, a2: (1.0 - al) / a0, z1: 0.0, z2: 0.0 }
    }
    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        if !y.is_finite() { self.z1 = 0.0; self.z2 = 0.0; return 0.0; }
        y
    }
}

/// 스테레오 에코: 250 ms 간격, 반복음은 점점 어두워짐(노래방 느낌), 좌우 13 ms 차이
struct Echo { l: Vec<f32>, r: Vec<f32>, w: usize, dl: usize, dr: usize, lpl: f32, lpr: f32, lp: f32 }
impl Echo {
    const FEEDBACK: f32 = 0.38;
    fn new(sr: f32) -> Self {
        let dl = (0.250 * sr) as usize;
        let dr = (0.263 * sr) as usize;
        Echo { l: vec![0.0; dl], r: vec![0.0; dr], w: 0, dl, dr, lpl: 0.0, lpr: 0.0, lp: 1.0 - (-2.0 * PI * 4500.0 / sr).exp() }
    }
    /// 입력 x → (L, R) 에코 신호
    #[inline]
    fn run(&mut self, x: f32) -> (f32, f32) {
        let (il, ir) = (self.w % self.dl, self.w % self.dr);
        let (yl, yr) = (self.l[il], self.r[ir]);
        self.lpl += (yl - self.lpl) * self.lp;
        self.lpr += (yr - self.lpr) * self.lp;
        self.l[il] = x + self.lpl * Self::FEEDBACK;
        self.r[ir] = x + self.lpr * Self::FEEDBACK;
        self.w = self.w.wrapping_add(1);
        (yl, yr)
    }
}

/// 리버브(Freeverb 구조: 병렬 콤 8 + 직렬 올패스 4, 좌우 따로). 잔향 약 1.6초.
struct Reverb { combs: [Vec<(Vec<f32>, usize, f32)>; 2], aps: [Vec<(Vec<f32>, usize)>; 2], fb: [f32; 8], pre: Vec<f32>, pw: usize }
impl Reverb {
    const DAMP: f32 = 0.35;
    fn new(sr: f32) -> Self {
        let k = sr / 44100.0;
        let combs_n = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
        let aps_n = [556, 441, 341, 225];
        let mk_c = |off: usize| combs_n.iter().map(|&n| (vec![0.0; (((n + off) as f32) * k * 1.15) as usize], 0usize, 0.0f32)).collect::<Vec<_>>();
        let mk_a = |off: usize| aps_n.iter().map(|&n| (vec![0.0; (((n + off) as f32) * k) as usize], 0usize)).collect::<Vec<_>>();
        let combs = [mk_c(0), mk_c(23)];
        // RT60 공식: 콤 피드백 g = 10^(-3·길이/(T60·sr))
        let mut fb = [0.0; 8];
        for (i, c) in combs[0].iter().enumerate() { fb[i] = 10f32.powf(-3.0 * c.0.len() as f32 / (1.6 * sr)); }
        Reverb { combs, aps: [mk_a(0), mk_a(23)], fb, pre: vec![0.0; (0.02 * sr) as usize], pw: 0 }
    }
    #[inline]
    fn run(&mut self, x: f32) -> (f32, f32) {
        // 20 ms 프리딜레이: 원음과 잔향을 분리해 가사가 또렷하게
        let i = self.pw % self.pre.len();
        let xin = self.pre[i] * 0.015;
        self.pre[i] = x;
        self.pw = self.pw.wrapping_add(1);
        let mut out = [0.0f32; 2];
        for ch in 0..2 {
            let mut acc = 0.0;
            for (j, (buf, idx, store)) in self.combs[ch].iter_mut().enumerate() {
                let y = buf[*idx];
                *store = y * (1.0 - Self::DAMP) + *store * Self::DAMP;
                buf[*idx] = xin + *store * self.fb[j];
                *idx = (*idx + 1) % buf.len();
                acc += y;
            }
            for (buf, idx) in self.aps[ch].iter_mut() {
                let b = buf[*idx];
                buf[*idx] = acc + b * 0.5;
                *idx = (*idx + 1) % buf.len();
                acc = b - acc;
            }
            out[ch] = if acc.is_finite() { acc } else { 0.0 };
        }
        (out[0], out[1])
    }
}

/// 사용자가 조절하는 값(0..1). 볼륨 0.5 = 원래 크기, 1.0 = 4배(+12 dB)
#[derive(Clone, Copy)]
pub struct Controls { pub on: bool, pub volume: f32, pub echo: f32, pub reverb: f32 }

pub struct Chain {
    hpf: Hpf, echo: Echo, reverb: Reverb,
    g_on: Smooth, g_vol: Smooth, g_echo: Smooth, g_rev: Smooth,
    lim: f32, lim_rel: f32,
}

impl Chain {
    pub fn new(sr: f32) -> Self {
        Chain {
            hpf: Hpf::new(90.0, sr), echo: Echo::new(sr), reverb: Reverb::new(sr),
            // 켜기/끄기는 30 ms 페이드(팝 노이즈 방지)
            g_on: Smooth::new(0.0, 30.0, sr), g_vol: Smooth::new(0.0, 20.0, sr), g_echo: Smooth::new(0.0, 20.0, sr), g_rev: Smooth::new(0.0, 20.0, sr),
            lim: 1.0, lim_rel: 1.0 - (-1.0 / (0.15 * sr)).exp(),
        }
    }

    /// 마이크 모노 입력 → 스테레오 출력(out_l, out_r). 반환값: 입력 피크(레벨 표시용)
    pub fn process(&mut self, mic: &[f32], out_l: &mut [f32], out_r: &mut [f32], c: Controls) -> f32 {
        const CEIL: f32 = 0.891; // -1 dBFS
        let vol_target = 4.0 * c.volume * c.volume; // 제곱 곡선: 50% = 원래 크기, 100% = +12 dB
        let on_target = if c.on { 1.0 } else { 0.0 };
        let mut peak = 0.0f32;
        for i in 0..mic.len() {
            let raw = if mic[i].is_finite() { mic[i] } else { 0.0 };
            peak = peak.max(raw.abs());
            let x = self.hpf.run(raw) * self.g_vol.next(vol_target);
            let (el, er) = self.echo.run(x);
            let (rl, rr) = self.reverb.run(x);
            let (ge, gr) = (self.g_echo.next(c.echo * 0.8), self.g_rev.next(c.reverb * 1.6));
            let gon = self.g_on.next(on_target);
            let mut l = (x + el * ge + rl * gr) * gon;
            let mut r = (x + er * ge + rr * gr) * gon;
            // 리미터: 순간적으로 줄이고 천천히 복귀(스피커 보호)
            let pk = l.abs().max(r.abs());
            let need = if pk > CEIL { CEIL / pk } else { 1.0 };
            self.lim = if need < self.lim { need } else { self.lim + (1.0 - self.lim) * self.lim_rel };
            l = (l * self.lim).clamp(-CEIL, CEIL);
            r = (r * self.lim).clamp(-CEIL, CEIL);
            out_l[i] = l;
            out_r[i] = r;
        }
        peak
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SR: f32 = 48000.0;

    fn run(c: Controls, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut ch = Chain::new(SR);
        let (mut l, mut r) = (vec![0.0; input.len()], vec![0.0; input.len()]);
        ch.process(input, &mut l, &mut r, c);
        (l, r)
    }

    #[test]
    fn off_is_silent() {
        let x: Vec<f32> = (0..48000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let (l, r) = run(Controls { on: false, volume: 1.0, echo: 1.0, reverb: 1.0 }, &x);
        assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
    }

    #[test]
    fn echo_repeats_after_250ms() {
        // 볼륨/에코 스무딩이 자리 잡은 뒤 임펄스
        let mut x = vec![0.0f32; 48000 * 2];
        x[24000] = 0.5;
        let (l, _) = run(Controls { on: true, volume: 0.5, echo: 1.0, reverb: 0.0 }, &x);
        let at = |a: usize, b: usize| l[a..b].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let first = at(24000 + 11900, 24000 + 12100);
        let second = at(24000 + 23900, 24000 + 24100);
        assert!(first > 0.1, "first echo {first}");
        assert!(second < first && second > first * 0.1, "second {second} vs {first}");
        assert!(at(24000 + 3000, 24000 + 11000) < 0.01, "no echo before 250 ms");
    }

    #[test]
    fn reverb_tail_decays() {
        let mut x = vec![0.0f32; 48000 * 4];
        x[24000] = 0.5;
        let (l, _) = run(Controls { on: true, volume: 0.5, echo: 0.0, reverb: 1.0 }, &x);
        let rms = |a: usize, b: usize| (l[a..b].iter().map(|v| v * v).sum::<f32>() / (b - a) as f32).sqrt();
        let early = rms(24000 + 2400, 24000 + 9600);
        let late = rms(24000 + 48000 * 2, 24000 + 48000 * 2 + 7200);
        assert!(early > 1e-4, "reverb present {early}");
        assert!(late < early * 0.03, "decays: {early} -> {late}");
    }

    #[test]
    fn loud_input_never_exceeds_ceiling_or_nan() {
        let mut x: Vec<f32> = (0..48000 * 3).map(|i| (i as f32 * 0.02).sin() * 1.0).collect();
        x[100] = f32::NAN;
        x[200] = f32::INFINITY;
        let (l, r) = run(Controls { on: true, volume: 1.0, echo: 1.0, reverb: 1.0 }, &x);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite() && v.abs() <= 0.8911));
    }

    #[test]
    fn volume_half_is_unity() {
        let x: Vec<f32> = (0..48000).map(|i| (2.0 * PI * 1000.0 * i as f32 / SR).sin() * 0.1).collect();
        let (l, _) = run(Controls { on: true, volume: 0.5, echo: 0.0, reverb: 0.0 }, &x);
        let pk = l[24000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((pk / 0.1 - 1.0).abs() < 0.05, "{pk}");
    }
}
