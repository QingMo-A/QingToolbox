use super::*;
use aes_gcm::{aead::AeadInPlace, Aes256Gcm, KeyInit, Nonce};
use std::{ffi::c_void, net::UdpSocket};

extern "C" {
    fn qt_open(out: *mut *mut c_void, w: u32, h: u32, fps: u32) -> i32;
    fn qt_frame(d: *mut c_void, force: i32, dst: *mut u8, cap: u32) -> i32;
    fn qt_close(d: *mut c_void);
    fn qt_rate(d: *mut c_void, rate: u32) -> i32;
}
struct Encoder(*mut c_void);
impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe { qt_close(self.0) }
    }
}
fn size((w, h): (i32, i32), limit: i32) -> (u16, u16) {
    let edge = w.max(h).max(limit);
    let scale = |n: i32| ((i64::from(n) * i64::from(limit) / i64::from(edge)) as u16) & !1;
    (scale(w), scale(h))
}
impl Encoder {
    fn open((w, h): (u16, u16), fps: u64) -> Option<Self> {
        if w < 128 || h < 128 {
            return None;
        }
        let mut d = std::ptr::null_mut();
        let status = unsafe { qt_open(&mut d, w.into(), h.into(), fps as u32) };
        if status != 0 {
            eprintln!("desktop NVENC init {status}");
            return None;
        }
        Some(Self(d))
    }
}
const BLOCK: usize = 1160;
// Header: frame number, fragment index/count, total size. Fresh key per session.
// The full header is the GCM nonce; frame numbers never reset on quality changes.
fn send(udp: &UdpSocket, cipher: &Aes256Gcm, id: u32, bytes: &[u8]) -> Result<(), String> {
    let mut buf = [0u8; BLOCK + 28];
    buf[..4].copy_from_slice(&id.to_be_bytes());
    buf[6..8].copy_from_slice(&(bytes.len().div_ceil(BLOCK) as u16).to_be_bytes());
    buf[8..12].copy_from_slice(&(bytes.len() as u32).to_be_bytes());
    for (idx, part) in bytes.chunks(BLOCK).enumerate() {
        buf[4..6].copy_from_slice(&(idx as u16).to_be_bytes());
        let (head, payload) = buf.split_at_mut(12);
        payload[..part.len()].copy_from_slice(part);
        let tag = cipher
            .encrypt_in_place_detached(Nonce::from_slice(head), &[], &mut payload[..part.len()])
            .map_err(|_| "视频加密失败")?;
        payload[part.len()..part.len() + 16].copy_from_slice(&tag);
        udp.send(&buf[..part.len() + 28])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(super) enum End {
    Restart,
    Unsupported,
    Fallback,
    Stop,
}

// Only a real frame consumes a slot. Recheck an unchanged desktop promptly,
// but never burst a backlog after the desktop has been idle.
fn frame_deadline(due: Instant, now: Instant, period: Duration, captured: bool) -> Instant {
    if !captured {
        return now + Duration::from_millis(1);
    }
    if now.saturating_duration_since(due) >= period { now + period } else { due + period }
}

#[test]
fn empty_polls_do_not_consume_a_frame() {
    let due = Instant::now();
    let step = Duration::from_nanos(1_000_000_000 / 120);
    let retry = frame_deadline(due, due, step, false);
    assert!(retry > due && retry < due + step);
    assert_eq!(frame_deadline(due, retry, step, true), due + step);
    let resumed = due + Duration::from_secs(3);
    assert_eq!(frame_deadline(due, resumed, step, true), resumed + step);
}

// Dual-stack TCP accepts IPv4 as ::ffff:x.y.z.w. A new Windows UDP
// socket is v6-only by default; use native IPv4, preserving real v6 scope.
fn video_address(mut addr: SocketAddr, port: u16) -> SocketAddr {
    addr.set_port(port);
    match addr.ip().to_canonical() {
        std::net::IpAddr::V4(v4) => SocketAddr::new(v4.into(), port),
        _ => addr,
    }
}

#[test]
fn mapped_control_socket_sends_native_udp() {
    let recv = UdpSocket::bind("127.0.0.1:0").unwrap();
    recv.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    let mapped = "[::ffff:127.0.0.1]:4321".parse().unwrap();
    let tx = UdpSocket::bind(video_address(mapped, 0)).unwrap();
    tx.connect(video_address(mapped, recv.local_addr().unwrap().port())).unwrap();
    tx.send(b"video").unwrap();
    let mut packet = [0; 5];
    assert_eq!(recv.recv(&mut packet).unwrap(), 5);
    assert_eq!(&packet, b"video");
    assert_eq!(video_address("[fe80::1%17]:42".parse().unwrap(), 1234),
        "[fe80::1%17]:1234".parse().unwrap());
}

pub(super) fn run(
    stream: &mut TcpStream,
    transport: &mut TransportState,
    port: u16,
    dims: (i32, i32),
    control: bool,
    resilient: bool,
    drag: &mut DragGuard,
    alive: impl Fn() -> bool,
) -> Result<End, String> {
    let local = video_address(stream.local_addr().map_err(|e| e.to_string())?, 0);
    let peer = video_address(stream.peer_addr().map_err(|e| e.to_string())?, port);
    let Ok(udp) = UdpSocket::bind(local) else {
        diag::record(L::Warning, E::DesktopUdpBindFailed, R::Network, None, None, false);
        return Ok(End::Unsupported);
    };
    if udp.connect(peer).is_err() || udp.set_nonblocking(true).is_err() {
        diag::record(L::Warning, E::DesktopUdpConnectFailed, R::Network, None, None, false);
        return Ok(End::Unsupported);
    }
    let mut profile = (1920, 60);
    let mut wh = size(dims, profile.0);
    let Some(mut encoder) = Encoder::open(wh, profile.1) else {
        diag::record(L::Warning, E::DesktopEncoderUnavailable, R::Unexpected, None, None, false);
        return Ok(End::Unsupported);
    };
    let mut key = [0u8; 32];
    getrandom::fill(&mut key).map_err(|e| e.to_string())?;
    let cipher = Aes256Gcm::new((&key).into());
    let mut offer = if resilient { b"QAV2" } else { b"QAV1" }.to_vec();
    offer.extend_from_slice(&key);
    offer.extend_from_slice(
        &udp.local_addr()
            .map_err(|e| e.to_string())?
            .port()
            .to_be_bytes(),
    );
    offer.extend_from_slice(&wh.0.to_be_bytes());
    offer.extend_from_slice(&wh.1.to_be_bytes());
    write_encrypted(stream, transport, &offer)?;
    diag::record(L::Information, E::DesktopUdpReady, R::None, None, None, false);
    let mut id = 0u32;
    let mut buf = vec![0u8; 2_000_000];
    let mut force = true;
    let mut check = Instant::now();
    let mut next = Instant::now();
    let mut poll_at = next;
    let mut last = Instant::now();
    let mut last_key = None::<Instant>;
    let mut failed = false;
    let mut started = false;
    let mut send_errors = 0;
    let mut bitrate = 16u32;
    let mut last_change = Instant::now();
    stream.set_nonblocking(true).map_err(|e| e.to_string())?;
    loop {
        if last.elapsed() > Duration::from_secs(3) {
            return Ok(End::Stop);
        }
        if check.elapsed() >= Duration::from_millis(15) {
            if !alive() {
                return Ok(End::Stop);
            }
            check = Instant::now();
        }
        let ready = match stream.peek(&mut [0]) {
            Ok(0) => return Ok(End::Stop),
            Ok(_) => true,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                false
            }
            Err(e) => return Err(e.to_string()),
        };
        if ready {
            stream.set_nonblocking(false).map_err(|e| e.to_string())?;
            let cmd = read_encrypted_timeout(stream, transport, Duration::from_secs(1))?;
            if !alive() || cmd == b"stop" {
                return Ok(End::Stop);
            }
            last = Instant::now();
            started = true;
            let mut reset = false;
            if resilient && (cmd == b"restart" || failed) && cmd != b"jpeg" {
                write_encrypted(stream, transport, b"RETRY")?;
                return Ok(End::Restart);
            }
            if cmd == b"jpeg" || failed {
                write_encrypted(stream, transport, b"JPEG")?;
                return Ok(End::Fallback);
            }
            if resilient && cmd.starts_with(b"rate:") {
                let value = parse_rate(&cmd).ok_or("无效码率")?;
                if value != bitrate && last_change.elapsed() >= Duration::from_millis(250) {
                    if unsafe { qt_rate(encoder.0, value) } == 0 {
                        bitrate = value;
                    } else {
                        write_encrypted(stream, transport, b"RETRY")?;
                        return Ok(End::Restart);
                    }
                    last_change = Instant::now();
                }
            } else if let Some(q) = parse_profile(&cmd) {
                if q != profile {
                    drop(encoder);
                    wh = size(dims, q.0);
                    let Some(new) = Encoder::open(wh, q.1) else {
                        if resilient {
                            write_encrypted(stream, transport, b"RETRY")?;
                            return Ok(End::Restart);
                        }
                        write_encrypted(stream, transport, b"JPEG")?;
                        return Ok(End::Fallback);
                    };
                    encoder = new;
                    profile = q;
                    next = Instant::now();
                    poll_at = next;
                    bitrate = match q.0 {
                        2560 => 28,
                        1920 => 16,
                        _ => 9,
                    } * if q.1 > 60 { 3 } else { 2 }
                        / 2;
                    reset = true;
                    force = true;
                    last_key = None;
                }
            } else if cmd == b"idr" {
                force = true
            } else if control && cmd != b"frame" {
                input(&cmd, dims, true, drag)?
            }
            let (x, y) = cursor().unwrap_or((0, 0));
            let mut ack = vec![u8::from(reset)];
            for n in [normalized(x, dims.0), normalized(y, dims.1), wh.0, wh.1] {
                ack.extend_from_slice(&n.to_be_bytes())
            }
            ack.extend_from_slice(&id.to_be_bytes());
            if resilient {
                ack.push(bitrate as u8);
            }
            write_encrypted(stream, transport, &ack)?;
            stream.set_nonblocking(true).map_err(|e| e.to_string())?;
        }
        let now = Instant::now();
        if !started || failed {
            thread::sleep(Duration::from_millis(1));
            continue;
        }
        if now < poll_at {
            thread::sleep((poll_at - now).min(Duration::from_millis(2)));
            continue;
        }
        let period = Duration::from_nanos(1_000_000_000 / profile.1);
        if last_key.is_some_and(|t| t.elapsed() > Duration::from_secs(1)) {
            force = true;
        }
        let request = force && last_key.map_or(true, |t| t.elapsed() >= Duration::from_millis(120));
        let n = unsafe {
            qt_frame(
                encoder.0,
                request as i32,
                buf.as_mut_ptr(),
                buf.len() as u32,
            )
        };
        if n < 0 {
            diag::record(L::Warning, E::DesktopCaptureFailed, R::Unexpected, None, None, true);
            failed = true;
            continue;
        }
        poll_at = frame_deadline(next, now, period, n > 0);
        if n == 0 {
            continue;
        }
        next = poll_at;
        if request {
            force = false;
            last_key = Some(Instant::now())
        }
        id = id.checked_add(1).ok_or("视频会话已到上限")?;
        if !alive() {
            return Ok(End::Stop);
        }
        if send(&udp, &cipher, id, &buf[..n as usize]).is_err() {
            force = true;
            send_errors += 1;
            failed = send_errors >= 5;
            if failed { diag::record(L::Warning, E::DesktopUdpSendFailed, R::Network, None, None, true); }
        } else {
            send_errors = 0;
        }
    }
}

fn parse_rate(cmd: &[u8]) -> Option<u32> {
    let rate = std::str::from_utf8(cmd)
        .ok()?
        .strip_prefix("rate:")?
        .parse()
        .ok()?;
    (10..=100).contains(&rate).then_some(rate)
}

#[test]
fn bitrate_limits() {
    for v in [10, 24, 100] {
        assert_eq!(parse_rate(format!("rate:{v}").as_bytes()), Some(v))
    }
    for v in ["rate:9", "rate:101", "rate:30:tap", "rate:-1"] {
        assert_eq!(parse_rate(v.as_bytes()), None)
    }
}

#[test]
fn udp_frame_vector() {
    let recv = UdpSocket::bind("127.0.0.1:0").unwrap();
    recv.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
    tx.connect(recv.local_addr().unwrap()).unwrap();
    let cipher = Aes256Gcm::new((&[7u8; 32]).into());
    send(&tx, &cipher, 1, &[0, 0, 0, 1, 103]).unwrap();
    let mut buf = [0u8; 1200];
    let n = recv.recv(&mut buf).unwrap();
    assert_eq!(
        hex(&buf[..n]),
        "00000001000000010000000591fcdc778a65a59aa26e226bee42865152b437ce3d"
    );
    assert_eq!(size((2560, 1440), 1920), (1920, 1080));
}
