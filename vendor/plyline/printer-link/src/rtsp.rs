// SPDX-License-Identifier: AGPL-3.0-or-later
//! Minimalny klient RTSP (RFC 2326) dla kamer drukarek – używany przez kamerę Bambu Lab
//! X1/H2D (RTSPS, port 322).
//!
//! - żądania `OPTIONS`, `DESCRIBE` (SDP), `SETUP` z RTP przeplatanym w połączeniu TCP
//!   (`RTP/AVP/TCP;interleaved=0-1`), `PLAY`, `TEARDOWN`; podtrzymanie przez `OPTIONS`,
//! - uwierzytelnianie Basic i Digest (MD5, [`crate::digest`]),
//! - obraz: RTP/JPEG (RFC 2435 – nagłówki JPEG odtwarzane z tabel kwantyzacji)
//!   albo RTP H.264 (RFC 6184: pojedyncze NAL, STAP-A, FU-A) dekodowane biblioteką
//!   OpenH264 (crate `openh264`, kompilowana ze źródeł) w osobnym wątku i kodowane do JPEG
//!   (najwyżej [`MAX_FPS`] klatek na sekundę – podgląd, nie nagranie).
//!
//! Klient działa na dowolnym strumieniu (`AsyncRead + AsyncWrite`); TLS zestawia wywołujący.

use crate::{Error, Result};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

/// Najwięcej klatek JPEG na sekundę z dekodera H.264.
pub const MAX_FPS: u32 = 10;
/// Odbiorca gotowych klatek JPEG.
pub type Sink = Arc<dyn Fn(Vec<u8>) + Send + Sync>;

// ---------- base64 ----------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub(crate) fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for ch in s.bytes().filter(|b| !b.is_ascii_whitespace() && *b != b'=') {
        let v = B64.iter().position(|&x| x == ch)? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

// ---------- SDP ----------

#[derive(Debug, Clone, PartialEq)]
pub enum Codec {
    /// H.264 z zestawami parametrów (SPS, PPS) z `sprop-parameter-sets`.
    H264 { params: Vec<Vec<u8>> },
    /// RTP/JPEG (RFC 2435).
    Jpeg,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub codec: Codec,
    pub payload_type: u8,
    /// Pełny adres ścieżki do `SETUP`.
    pub control: String,
}

/// Adres ścieżki z atrybutu `a=control` względem adresu bazowego.
fn resolve(base: &str, control: &str) -> String {
    if control.is_empty() || control == "*" {
        base.to_string()
    } else if control.starts_with("rtsp://") || control.starts_with("rtsps://") {
        control.to_string()
    } else {
        format!("{}/{}", base.trim_end_matches('/'), control.trim_start_matches('/'))
    }
}

/// Pierwsza ścieżka wideo z opisu SDP.
pub fn parse_sdp(sdp: &str, base: &str) -> Result<Track> {
    struct Media {
        video: bool,
        pts: Vec<u8>,
        rtpmap: Vec<(u8, String)>,
        fmtp: Vec<(u8, String)>,
        control: String,
    }
    let mut media: Vec<Media> = Vec::new();
    for line in sdp.lines().map(str::trim) {
        if let Some(m) = line.strip_prefix("m=") {
            let mut parts = m.split_whitespace();
            let video = parts.next() == Some("video");
            let pts = parts.skip(2).filter_map(|p| p.parse().ok()).collect();
            media.push(Media { video, pts, rtpmap: Vec::new(), fmtp: Vec::new(), control: String::new() });
            continue;
        }
        let Some(m) = media.last_mut() else { continue };
        let pt_and = |rest: &str| {
            let (pt, v) = rest.split_once(' ')?;
            Some((pt.trim().parse::<u8>().ok()?, v.trim().to_string()))
        };
        if let Some(r) = line.strip_prefix("a=rtpmap:") {
            m.rtpmap.extend(pt_and(r));
        } else if let Some(r) = line.strip_prefix("a=fmtp:") {
            m.fmtp.extend(pt_and(r));
        } else if let Some(c) = line.strip_prefix("a=control:") {
            m.control = c.trim().to_string();
        }
    }
    let mut unsupported = None;
    for m in media.iter().filter(|m| m.video) {
        for &pt in &m.pts {
            let enc = m.rtpmap.iter().find(|r| r.0 == pt).map(|r| r.1.clone());
            let name = enc.as_deref().map(|e| e.split('/').next().unwrap_or(e).to_ascii_uppercase());
            let codec = match (name.as_deref(), pt) {
                (Some("H264"), _) => {
                    let fmtp = m.fmtp.iter().find(|f| f.0 == pt).map(|f| f.1.as_str()).unwrap_or("");
                    let params = fmtp.split(';').filter_map(|kv| kv.trim().strip_prefix("sprop-parameter-sets=")).flat_map(|v| v.split(',')).filter_map(b64_decode).filter(|p| !p.is_empty()).collect();
                    Codec::H264 { params }
                }
                (Some("JPEG"), _) | (None, 26) => Codec::Jpeg,
                (other, _) => {
                    unsupported.get_or_insert_with(|| other.map(str::to_string).unwrap_or_else(|| format!("RTP {pt}")));
                    continue;
                }
            };
            return Ok(Track { codec, payload_type: pt, control: resolve(base, &m.control) });
        }
    }
    Err(Error::Protocol(match unsupported {
        Some(c) => i18n::tr!("the camera stream uses {codec}, which this program cannot decode", codec = c),
        None => i18n::tr!("the camera stream has no video"),
    }))
}

// ---------- RTP ----------

#[derive(Debug, PartialEq)]
pub struct Rtp<'a> {
    pub marker: bool,
    pub payload_type: u8,
    pub seq: u16,
    pub timestamp: u32,
    pub payload: &'a [u8],
}

pub fn parse_rtp(b: &[u8]) -> Option<Rtp<'_>> {
    if b.len() < 12 || b[0] >> 6 != 2 {
        return None;
    }
    let cc = (b[0] & 0x0F) as usize;
    let mut start = 12 + 4 * cc;
    if b[0] & 0x10 != 0 {
        let ext = b.get(start + 2..start + 4)?;
        start += 4 + 4 * u16::from_be_bytes([ext[0], ext[1]]) as usize;
    }
    let mut end = b.len();
    if b[0] & 0x20 != 0 {
        end = end.checked_sub(*b.last()? as usize)?;
    }
    Some(Rtp { marker: b[1] & 0x80 != 0, payload_type: b[1] & 0x7F, seq: u16::from_be_bytes([b[2], b[3]]), timestamp: u32::from_be_bytes([b[4], b[5], b[6], b[7]]), payload: b.get(start..end)? })
}

// ---------- H.264 (RFC 6184) ----------

const START: [u8; 4] = [0, 0, 0, 1];

/// Składa pakiety RTP w pełne klatki (access unit) w formacie Annex B.
#[derive(Default)]
pub struct H264Depack {
    au: Vec<u8>,
    fu: Option<Vec<u8>>,
    timestamp: Option<u32>,
    seq: Option<u16>,
}

impl H264Depack {
    /// Klatki zakończone tym pakietem (koniec: bit marker albo nowy znacznik czasu).
    pub fn push(&mut self, rtp: &Rtp) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        if let Some(prev) = self.seq
            && rtp.seq != prev.wrapping_add(1)
        {
            // Zgubiony pakiet – niepełna klatka do kosza.
            self.au.clear();
            self.fu = None;
        }
        self.seq = Some(rtp.seq);
        if self.timestamp != Some(rtp.timestamp) && !self.au.is_empty() {
            out.push(std::mem::take(&mut self.au));
        }
        self.timestamp = Some(rtp.timestamp);
        let p = rtp.payload;
        let Some(&first) = p.first() else { return out };
        match first & 0x1F {
            1..=23 => {
                self.au.extend_from_slice(&START);
                self.au.extend_from_slice(p);
            }
            24 => {
                // STAP-A: [rozmiar u16][NAL]…
                let mut i = 1;
                while i + 2 <= p.len() {
                    let n = u16::from_be_bytes([p[i], p[i + 1]]) as usize;
                    i += 2;
                    let Some(nal) = p.get(i..i + n) else { break };
                    self.au.extend_from_slice(&START);
                    self.au.extend_from_slice(nal);
                    i += n;
                }
            }
            28 if p.len() > 2 => {
                // FU-A: wskaźnik, nagłówek (S, E, typ), fragment.
                let (start, end) = (p[1] & 0x80 != 0, p[1] & 0x40 != 0);
                if start {
                    let mut nal = vec![(first & 0xE0) | (p[1] & 0x1F)];
                    nal.extend_from_slice(&p[2..]);
                    self.fu = Some(nal);
                } else if let Some(nal) = self.fu.as_mut() {
                    nal.extend_from_slice(&p[2..]);
                }
                if end && let Some(nal) = self.fu.take() {
                    self.au.extend_from_slice(&START);
                    self.au.extend_from_slice(&nal);
                }
            }
            _ => {} // STAP-B, MTAP, FU-B – kamery ich nie używają
        }
        if rtp.marker && !self.au.is_empty() {
            out.push(std::mem::take(&mut self.au));
        }
        out
    }
}

/// Czy klatka Annex B zawiera obraz kluczowy (IDR) albo SPS – od niej można dekodować.
pub fn is_keyframe(au: &[u8]) -> bool {
    au.windows(4).any(|w| w[..3] == [0, 0, 1] && matches!(w[3] & 0x1F, 5 | 7))
}

/// Dekoder H.264 → JPEG w osobnym wątku (dekodowanie nie blokuje zadań tokio).
/// Wątek kończy się sam, gdy ta struktura zniknie (koniec kolejki).
pub struct H264ToJpeg {
    tx: std::sync::mpsc::SyncSender<Vec<u8>>,
    /// Kolejka była pełna – pomijaj klatki do najbliższej kluczowej.
    skip_to_key: bool,
}

impl H264ToJpeg {
    pub fn start(params: Vec<Vec<u8>>, sink: Sink) -> Result<H264ToJpeg> {
        let mut decoder = openh264::decoder::Decoder::new().map_err(|e| Error::Protocol(i18n::tr!("H.264 decoder: {err}", err = e)))?;
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(16);
        std::thread::Builder::new()
            .name("h264-camera".into())
            .spawn(move || {
                for p in params {
                    let mut nal = START.to_vec();
                    nal.extend_from_slice(&p);
                    let _ = decoder.decode(&nal);
                }
                let every = Duration::from_millis(1000 / MAX_FPS as u64);
                let mut last: Option<Instant> = None;
                for au in rx {
                    // Błędy pojedynczych klatek (np. brak obrazu kluczowego) – dalej.
                    let Ok(Some(yuv)) = decoder.decode(&au) else { continue };
                    if last.is_some_and(|t| t.elapsed() < every) {
                        continue;
                    }
                    if let Some(jpeg) = yuv_to_jpeg(&yuv) {
                        last = Some(Instant::now());
                        sink(jpeg);
                    }
                }
            })
            .map_err(|e| Error::Protocol(e.to_string()))?;
        Ok(H264ToJpeg { tx, skip_to_key: true })
    }

    /// Przekazuje klatkę do dekodera; gdy ten nie nadąża, czeka na następną kluczową.
    pub fn push(&mut self, au: Vec<u8>) -> Result<()> {
        if self.skip_to_key {
            if !is_keyframe(&au) {
                return Ok(());
            }
            self.skip_to_key = false;
        }
        match self.tx.try_send(au) {
            Ok(()) => Ok(()),
            Err(std::sync::mpsc::TrySendError::Full(_)) => {
                self.skip_to_key = true;
                Ok(())
            }
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => Err(Error::Protocol(i18n::tr!("H.264 decoder stopped"))),
        }
    }
}

fn yuv_to_jpeg(yuv: &openh264::decoder::DecodedYUV) -> Option<Vec<u8>> {
    use openh264::formats::YUVSource;
    let (w, h) = yuv.dimensions();
    if w == 0 || h == 0 || w > u16::MAX as usize || h > u16::MAX as usize {
        return None;
    }
    let mut rgb = vec![0u8; w * h * 3];
    yuv.write_rgb8(&mut rgb);
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 80).encode(&rgb, w as u16, h as u16, jpeg_encoder::ColorType::Rgb).ok()?;
    Some(out)
}

// ---------- RTP/JPEG (RFC 2435) ----------

/// Tabele kwantyzacji JPEG (Annex K) w kolejności zygzakowej: luminancja, chrominancja.
const DEFAULT_Q: [u8; 128] = [
    16, 11, 12, 14, 12, 10, 16, 14, 13, 14, 18, 17, 16, 19, 24, 40, 26, 24, 22, 22, 24, 49, 35, 37, 29, 40, 58, 51, 61, 60, 57, 51, 56, 55, 64, 72, 92, 78, 64, 68, 87, 69, 55, 56, 80, 109, 81, 87,
    95, 98, 103, 104, 103, 62, 77, 113, 121, 112, 100, 120, 92, 101, 103, 99, //
    17, 18, 18, 24, 21, 24, 47, 26, 26, 47, 99, 66, 56, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

/// Tabele dla współczynnika jakości `q` 1..99 (jak w libjpeg).
pub fn quant_tables(q: u8) -> Vec<u8> {
    let f = q.clamp(1, 99) as u32;
    let scale = if f < 50 { 5000 / f } else { 200 - 2 * f };
    DEFAULT_Q.iter().map(|&v| ((v as u32 * scale + 50) / 100).clamp(1, 255) as u8).collect()
}

// Standardowe tabele Huffmana (JPEG Annex K.3).
const LUM_DC_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const CHM_DC_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const DC_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const LUM_AC_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7D];
const LUM_AC_VALS: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xA1, 0x08, 0x23, 0x42, 0xB1, 0xC1, 0x15, 0x52, 0xD1, 0xF0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0A, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3, 0xC4, 0xC5,
    0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8,
    0xF9, 0xFA,
];
const CHM_AC_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
const CHM_AC_VALS: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xA1, 0xB1, 0xC1, 0x09, 0x23, 0x33, 0x52, 0xF0,
    0x15, 0x62, 0x72, 0xD1, 0x0A, 0x16, 0x24, 0x34, 0xE1, 0x25, 0xF1, 0x17, 0x18, 0x19, 0x1A, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
    0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
    0x88, 0x89, 0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3,
    0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8,
    0xF9, 0xFA,
];

/// Nagłówki pliku JPEG dla klatki RTP/JPEG (typ 0 = 4:2:2, 1 = 4:2:0).
pub fn jpeg_headers(kind: u8, width: u16, height: u16, tables: &[u8], restart: u16) -> Vec<u8> {
    let mut h = vec![0xFF, 0xD8];
    let n = (tables.len() / 64).clamp(1, 2);
    h.extend_from_slice(&[0xFF, 0xDB]);
    h.extend_from_slice(&((2 + 65 * n) as u16).to_be_bytes());
    for t in 0..n {
        h.push(t as u8);
        h.extend_from_slice(&tables[t * 64..t * 64 + 64]);
    }
    if restart > 0 {
        h.extend_from_slice(&[0xFF, 0xDD, 0, 4]);
        h.extend_from_slice(&restart.to_be_bytes());
    }
    h.extend_from_slice(&[0xFF, 0xC0, 0, 17, 8]);
    h.extend_from_slice(&height.to_be_bytes());
    h.extend_from_slice(&width.to_be_bytes());
    let chroma_q = (n - 1) as u8;
    h.extend_from_slice(&[3, 0, if kind == 0 { 0x21 } else { 0x22 }, 0, 1, 0x11, chroma_q, 2, 0x11, chroma_q]);
    for (class_id, bits, vals) in [(0x00u8, &LUM_DC_BITS, &DC_VALS[..]), (0x10, &LUM_AC_BITS, &LUM_AC_VALS[..]), (0x01, &CHM_DC_BITS, &DC_VALS[..]), (0x11, &CHM_AC_BITS, &CHM_AC_VALS[..])] {
        h.extend_from_slice(&[0xFF, 0xC4]);
        h.extend_from_slice(&((3 + 16 + vals.len()) as u16).to_be_bytes());
        h.push(class_id);
        h.extend_from_slice(bits);
        h.extend_from_slice(vals);
    }
    h.extend_from_slice(&[0xFF, 0xDA, 0, 12, 3, 0, 0x00, 1, 0x11, 2, 0x11, 0, 63, 0]);
    h
}

/// Składa pakiety RTP/JPEG w pliki JPEG.
#[derive(Default)]
pub struct JpegDepack {
    scan: Vec<u8>,
    /// (typ, szerokość, wysokość, tabele, interwał restartu) bieżącej klatki.
    head: Option<(u8, u16, u16, Vec<u8>, u16)>,
    timestamp: Option<u32>,
    next_offset: u32,
    /// Ostatnie tabele przesłane w pakiecie (Q ≥ 128) – mogą przyjść tylko raz.
    cached: Option<(u8, Vec<u8>)>,
}

impl JpegDepack {
    pub fn push(&mut self, rtp: &Rtp) -> Option<Vec<u8>> {
        let p = rtp.payload;
        if p.len() < 8 {
            return None;
        }
        let offset = u32::from_be_bytes([0, p[1], p[2], p[3]]);
        let (kind, q, w, h) = (p[4], p[5], p[6] as u16 * 8, p[7] as u16 * 8);
        let mut i = 8;
        let mut restart = 0;
        if (64..128).contains(&kind) {
            restart = u16::from_be_bytes([*p.get(8)?, *p.get(9)?]);
            i += 4;
        }
        if offset == 0 {
            self.scan.clear();
            self.head = None;
            self.timestamp = Some(rtp.timestamp);
            let tables = if q >= 128 {
                let (precision, len) = (*p.get(i + 1)?, u16::from_be_bytes([*p.get(i + 2)?, *p.get(i + 3)?]) as usize);
                i += 4;
                if precision != 0 {
                    return None; // tabele 16-bitowe – nieobsługiwane
                }
                if len == 0 {
                    self.cached.as_ref().filter(|c| c.0 == q)?.1.clone()
                } else {
                    let t = p.get(i..i + len)?.to_vec();
                    i += len;
                    self.cached = Some((q, t.clone()));
                    t
                }
            } else {
                quant_tables(q)
            };
            if kind % 64 > 1 || tables.len() < 64 {
                return None;
            }
            self.head = Some((kind % 64, w, h, tables, restart));
        } else if self.timestamp != Some(rtp.timestamp) || offset != self.next_offset {
            self.head = None; // brakujący fragment
            return None;
        }
        let data = p.get(i..)?;
        self.scan.extend_from_slice(data);
        self.next_offset = offset + data.len() as u32;
        if !rtp.marker {
            return None;
        }
        let (kind, w, h, tables, restart) = self.head.take()?;
        let mut out = jpeg_headers(kind, w, h, &tables, restart);
        out.append(&mut self.scan);
        if !out.ends_with(&[0xFF, 0xD9]) {
            out.extend_from_slice(&[0xFF, 0xD9]);
        }
        Some(out)
    }
}

// ---------- RTSP ----------

#[derive(Debug, Clone)]
pub struct Response {
    pub code: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.0.eq_ignore_ascii_case(name)).map(|h| h.1.as_str())
    }
}

/// Wiadomość z połączenia: pakiet przeplatany (`$`, kanał, dane) albo odpowiedź RTSP.
#[derive(Debug)]
pub enum Message {
    Data(u8, Vec<u8>),
    Response(Response),
}

enum Auth {
    Basic(String),
    Digest(crate::digest::Challenge),
}

/// Połączenie RTSP z jedną kamerą.
pub struct Client<S> {
    io: BufReader<S>,
    url: String,
    user: String,
    password: String,
    /// Adres do komunikatów błędów (host:port).
    addr: String,
    cseq: u32,
    auth: Option<Auth>,
    session: Option<String>,
    keepalive: Duration,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Client<S> {
    /// `url` bez danych logowania, np. `rtsps://192.168.1.20:322/streaming/live/1`.
    pub fn new(stream: S, url: &str, user: &str, password: &str) -> Client<S> {
        let addr = url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or(url).to_string();
        Client {
            io: BufReader::new(stream),
            url: url.to_string(),
            user: user.to_string(),
            password: password.to_string(),
            addr,
            cseq: 0,
            auth: None,
            session: None,
            keepalive: Duration::from_secs(30),
        }
    }

    fn io_err(&self, e: impl std::fmt::Display) -> Error {
        Error::Connect(i18n::tr!("camera {addr}", addr = self.addr), e.to_string())
    }

    async fn send(&mut self, method: &str, uri: &str, extra: &[(&str, String)]) -> Result<()> {
        self.cseq += 1;
        let mut req = format!("{method} {uri} RTSP/1.0\r\nCSeq: {}\r\nUser-Agent: Plyline\r\n", self.cseq);
        match &mut self.auth {
            Some(Auth::Basic(b)) => req.push_str(&format!("Authorization: Basic {b}\r\n")),
            Some(Auth::Digest(ch)) => {
                let cnonce = format!("{:016x}", rand::random::<u64>());
                let h = crate::digest::authorization(ch, &self.user, &self.password, method, uri, &cnonce);
                req.push_str(&format!("Authorization: {h}\r\n"));
            }
            None => {}
        }
        if let Some(s) = &self.session {
            req.push_str(&format!("Session: {s}\r\n"));
        }
        for (k, v) in extra {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        req.push_str("\r\n");
        self.io.get_mut().write_all(req.as_bytes()).await.map_err(|e| self.io_err(e))?;
        self.io.get_mut().flush().await.map_err(|e| self.io_err(e))
    }

    async fn read_line(&mut self, out: &mut Vec<u8>) -> Result<()> {
        let mut limited = (&mut self.io).take(8192);
        let n = limited.read_until(b'\n', out).await.map_err(|e| Error::Protocol(e.to_string()))?;
        if n == 0 {
            return Err(self.io_err(i18n::tr!("connection closed")));
        }
        Ok(())
    }

    /// Następna wiadomość z połączenia (pomija śmieci między wiadomościami).
    pub async fn read_message(&mut self) -> Result<Message> {
        loop {
            let b = self.io.read_u8().await.map_err(|e| self.io_err(e))?;
            if b == b'$' {
                let channel = self.io.read_u8().await.map_err(|e| self.io_err(e))?;
                let len = self.io.read_u16().await.map_err(|e| self.io_err(e))? as usize;
                let mut data = vec![0; len];
                self.io.read_exact(&mut data).await.map_err(|e| self.io_err(e))?;
                return Ok(Message::Data(channel, data));
            }
            if b != b'R' {
                continue;
            }
            let mut line = vec![b];
            self.read_line(&mut line).await?;
            let status = String::from_utf8_lossy(&line).trim().to_string();
            let Some(rest) = status.strip_prefix("RTSP/1.0 ") else { continue };
            let (code, reason) = rest.split_once(' ').unwrap_or((rest, ""));
            let code: u16 = code.parse().map_err(|_| Error::Protocol(status.clone()))?;
            let mut headers = Vec::new();
            loop {
                let mut l = Vec::new();
                self.read_line(&mut l).await?;
                let l = String::from_utf8_lossy(&l).trim().to_string();
                if l.is_empty() {
                    break;
                }
                if let Some((k, v)) = l.split_once(':') {
                    headers.push((k.trim().to_string(), v.trim().to_string()));
                }
                if headers.len() > 64 {
                    return Err(Error::Protocol(i18n::tr!("camera: response header too long")));
                }
            }
            let mut r = Response { code, reason: reason.to_string(), headers, body: Vec::new() };
            let len: usize = r.header("Content-Length").and_then(|l| l.parse().ok()).unwrap_or(0);
            if len > 1 << 20 {
                return Err(Error::Protocol(i18n::tr!("camera: response header too long")));
            }
            r.body = vec![0; len];
            self.io.read_exact(&mut r.body).await.map_err(|e| self.io_err(e))?;
            return Ok(Message::Response(r));
        }
    }

    /// Żądanie z odpowiedzią; po 401 jedno ponowienie z uwierzytelnieniem.
    pub async fn request(&mut self, method: &str, uri: &str, extra: &[(&str, String)]) -> Result<Response> {
        for attempt in 0..2 {
            self.send(method, uri, extra).await?;
            let r = loop {
                let m = tokio::time::timeout(Duration::from_secs(10), self.read_message()).await.map_err(|_| self.io_err(i18n::tr!("timed out")))??;
                if let Message::Response(r) = m {
                    break r;
                }
            };
            if r.code == 401 {
                if attempt > 0 || self.user.is_empty() {
                    return Err(Error::Unauthorized);
                }
                let challenges: Vec<&str> = r.headers.iter().filter(|h| h.0.eq_ignore_ascii_case("WWW-Authenticate")).map(|h| h.1.as_str()).collect();
                self.auth = match challenges.iter().find_map(|c| crate::digest::parse(c)) {
                    Some(ch) => Some(Auth::Digest(ch)),
                    None if challenges.iter().any(|c| c.to_ascii_lowercase().starts_with("basic")) => Some(Auth::Basic(b64_encode(format!("{}:{}", self.user, self.password).as_bytes()))),
                    None => return Err(Error::Unauthorized),
                };
                continue;
            }
            if !(200..300).contains(&r.code) {
                return Err(Error::Protocol(i18n::tr!("camera: {method} returned {code} {reason}", method = method, code = r.code, reason = r.reason)));
            }
            return Ok(r);
        }
        Err(Error::Unauthorized)
    }

    /// `OPTIONS` i `DESCRIBE`: ścieżka wideo z opisu strumienia.
    pub async fn describe(&mut self) -> Result<Track> {
        let url = self.url.clone();
        self.request("OPTIONS", &url, &[]).await?;
        let r = self.request("DESCRIBE", &url, &[("Accept", "application/sdp".into())]).await?;
        let base = r.header("Content-Base").or(r.header("Content-Location")).unwrap_or(&url).to_string();
        parse_sdp(&String::from_utf8_lossy(&r.body), &base)
    }

    /// `DESCRIBE`, `SETUP` (RTP w tym połączeniu, kanały 0–1) i `PLAY`.
    pub async fn play(&mut self) -> Result<Track> {
        let track = self.describe().await?;
        let r = self.request("SETUP", &track.control, &[("Transport", "RTP/AVP/TCP;unicast;interleaved=0-1".into())]).await?;
        let session = r.header("Session").ok_or_else(|| Error::Protocol("RTSP: no Session".into()))?;
        let mut parts = session.split(';');
        self.session = parts.next().map(|s| s.trim().to_string());
        if let Some(t) = parts.find_map(|p| p.trim().strip_prefix("timeout=")).and_then(|t| t.parse::<u64>().ok()) {
            self.keepalive = Duration::from_secs((t / 2).max(5));
        }
        let url = self.url.clone();
        self.request("PLAY", &url, &[("Range", "npt=0.000-".into())]).await?;
        Ok(track)
    }

    /// Odbiera obraz i przekazuje klatki JPEG do `sink`, dopóki `keep_going()`.
    pub async fn stream(&mut self, track: &Track, sink: Sink, keep_going: impl Fn() -> bool) -> Result<()> {
        let mut h264 = match &track.codec {
            Codec::H264 { params } => Some((H264Depack::default(), H264ToJpeg::start(params.clone(), sink.clone())?)),
            Codec::Jpeg => None,
        };
        let mut jpeg = JpegDepack::default();
        let mut alive = Instant::now();
        loop {
            if !keep_going() {
                let url = self.url.clone();
                let _ = self.send("TEARDOWN", &url, &[]).await;
                return Ok(());
            }
            if alive.elapsed() >= self.keepalive {
                let url = self.url.clone();
                self.send("OPTIONS", &url, &[]).await?; // odpowiedź pominie read_message
                alive = Instant::now();
            }
            let m = tokio::time::timeout(Duration::from_secs(10), self.read_message()).await.map_err(|_| Error::Protocol(i18n::tr!("the camera is not sending images – check the access code")))??;
            let Message::Data(0, data) = m else { continue };
            let Some(rtp) = parse_rtp(&data) else { continue };
            if rtp.payload_type != track.payload_type {
                continue;
            }
            match h264.as_mut() {
                Some((depack, decoder)) => {
                    for au in depack.push(&rtp) {
                        decoder.push(au)?;
                    }
                }
                None => {
                    if let Some(frame) = jpeg.push(&rtp) {
                        sink(frame);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rtp(seq: u16, ts: u32, marker: bool, pt: u8, payload: &[u8]) -> Vec<u8> {
        let mut b = vec![0x80, pt | if marker { 0x80 } else { 0 }];
        b.extend_from_slice(&seq.to_be_bytes());
        b.extend_from_slice(&ts.to_be_bytes());
        b.extend_from_slice(&[0, 0, 0, 1]);
        b.extend_from_slice(payload);
        b
    }

    #[test]
    fn base64_roundtrip() {
        assert_eq!(b64_encode(b"bblp:12345678"), "YmJscDoxMjM0NTY3OA==");
        for s in ["", "a", "ab", "abc", "abcd"] {
            assert_eq!(b64_decode(&b64_encode(s.as_bytes())).unwrap(), s.as_bytes());
        }
        assert_eq!(b64_decode("Z0LAH9kA").unwrap(), vec![0x67, 0x42, 0xC0, 0x1F, 0xD9, 0x00]);
    }

    #[test]
    fn sdp_tracks() {
        let sdp = "v=0\r\nm=audio 0 RTP/AVP 97\r\na=rtpmap:97 MPEG4-GENERIC/44100\r\na=control:track0\r\n\
                   m=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\n\
                   a=fmtp:96 packetization-mode=1;sprop-parameter-sets=Z0LAH9kA,aM4G4g==;profile-level-id=42C01F\r\n\
                   a=control:streamid=1\r\n";
        let t = parse_sdp(sdp, "rtsps://h:322/streaming/live/1/").unwrap();
        assert_eq!(t.payload_type, 96);
        assert_eq!(t.control, "rtsps://h:322/streaming/live/1/streamid=1");
        let Codec::H264 { params } = t.codec else { panic!() };
        assert_eq!(params.len(), 2);
        assert_eq!(params[1], vec![0x68, 0xCE, 0x06, 0xE2]);
        let mjpeg = parse_sdp("m=video 0 RTP/AVP 26\r\na=control:rtsp://x/1\r\n", "rtsp://x").unwrap();
        assert_eq!((mjpeg.codec, mjpeg.control.as_str()), (Codec::Jpeg, "rtsp://x/1"));
        let e = parse_sdp("m=video 0 RTP/AVP 96\r\na=rtpmap:96 H265/90000\r\n", "u").unwrap_err().to_string();
        assert!(e.contains("H265"), "{e}");
    }

    #[test]
    fn h264_single_stap_and_fu() {
        let mut d = H264Depack::default();
        // STAP-A z SPS i PPS, potem IDR w trzech fragmentach FU-A.
        let stap = [24, 0, 2, 0x67, 0xAA, 0, 2, 0x68, 0xBB];
        assert!(d.push(&parse_rtp(&rtp(1, 100, false, 96, &stap)).unwrap()).is_empty());
        let fu = |s: bool, e: bool, data: &[u8]| {
            let mut v = vec![0x7C, 0x05 | if s { 0x80 } else { 0 } | if e { 0x40 } else { 0 }];
            v.extend_from_slice(data);
            v
        };
        assert!(d.push(&parse_rtp(&rtp(2, 100, false, 96, &fu(true, false, &[1, 2]))).unwrap()).is_empty());
        assert!(d.push(&parse_rtp(&rtp(3, 100, false, 96, &fu(false, false, &[3]))).unwrap()).is_empty());
        let out = d.push(&parse_rtp(&rtp(4, 100, true, 96, &fu(false, true, &[4]))).unwrap());
        assert_eq!(out, vec![vec![0, 0, 0, 1, 0x67, 0xAA, 0, 0, 0, 1, 0x68, 0xBB, 0, 0, 0, 1, 0x65, 1, 2, 3, 4]]);
        assert!(is_keyframe(&out[0]));
        // Pojedynczy NAL (P) zakończony nowym znacznikiem czasu zamiast bitu marker.
        assert!(d.push(&parse_rtp(&rtp(5, 200, false, 96, &[0x41, 9])).unwrap()).is_empty());
        let out = d.push(&parse_rtp(&rtp(6, 300, false, 96, &[0x41, 8])).unwrap());
        assert_eq!(out, vec![vec![0, 0, 0, 1, 0x41, 9]]);
        assert!(!is_keyframe(&out[0]));
        // Zgubiony pakiet – niepełna klatka odrzucona.
        assert!(d.push(&parse_rtp(&rtp(9, 400, true, 96, &[0x41, 7])).unwrap()).len() == 1);
    }

    /// Segmenty pliku JPEG: (znacznik, treść); dane skanu po SOS do końca.
    fn segments(j: &[u8]) -> (Vec<(u8, Vec<u8>)>, Vec<u8>) {
        let mut out = Vec::new();
        let mut i = 2;
        while i + 4 <= j.len() {
            let m = j[i + 1];
            let len = u16::from_be_bytes([j[i + 2], j[i + 3]]) as usize;
            out.push((m, j[i + 4..i + 2 + len].to_vec()));
            i += 2 + len;
            if m == 0xDA {
                return (out, j[i..].to_vec());
            }
        }
        (out, Vec::new())
    }

    #[test]
    fn rtp_jpeg_rebuilds_the_image() {
        // Prawdziwy JPEG 4:2:0 ze standardowymi tabelami Huffmana → pakiety RTP/JPEG
        // z tabelami w pakiecie (Q = 255) → złożony z powrotem plik.
        let (w, h) = (64u16, 32u16);
        let rgb: Vec<u8> = (0..w as usize * h as usize).flat_map(|i| [(i % 256) as u8, (i / 8) as u8, 90]).collect();
        let mut src = Vec::new();
        jpeg_encoder::Encoder::new(&mut src, 75).encode(&rgb, w, h, jpeg_encoder::ColorType::Rgb).unwrap();
        let (segs, scan) = segments(&src);
        let tables: Vec<u8> = segs.iter().filter(|s| s.0 == 0xDB).flat_map(|s| s.1.chunks(65).flat_map(|t| t[1..].to_vec()).collect::<Vec<_>>()).collect();
        assert_eq!(tables.len(), 128);
        let scan = &scan[..scan.len() - 2]; // bez EOI
        let mut d = JpegDepack::default();
        let mut out = None;
        for (n, chunk) in scan.chunks(100).enumerate() {
            let off = (n * 100) as u32;
            let mut p = vec![0, (off >> 16) as u8, (off >> 8) as u8, off as u8, 1, 255, (w / 8) as u8, (h / 8) as u8];
            if off == 0 {
                p.extend_from_slice(&[0, 0, 0, 128]);
                p.extend_from_slice(&tables);
            }
            p.extend_from_slice(chunk);
            let last = (n + 1) * 100 >= scan.len();
            out = d.push(&parse_rtp(&rtp(n as u16, 5, last, 26, &p)).unwrap());
        }
        let out = out.expect("klatka");
        let (osegs, oscan) = segments(&out);
        assert_eq!(&oscan[..oscan.len() - 2], scan);
        assert!(out.ends_with(&[0xFF, 0xD9]));
        let sof = |s: &[(u8, Vec<u8>)]| s.iter().find(|x| x.0 == 0xC0).unwrap().1.clone();
        assert_eq!(sof(&osegs)[1..5], sof(&segs)[1..5]); // wymiary
        assert_eq!(sof(&osegs)[7], 0x22); // 4:2:0
        let dqt: Vec<u8> = osegs.iter().filter(|s| s.0 == 0xDB).flat_map(|s| s.1.clone()).collect();
        assert_eq!(&dqt[1..65], &tables[..64]);
        assert_eq!(&dqt[66..130], &tables[64..]);
        // Q < 128: tabele z współczynnika jakości; 50 = tabele standardowe.
        assert_eq!(quant_tables(50), DEFAULT_Q.to_vec());
        assert_eq!(quant_tables(100)[0], 1);
    }
}
