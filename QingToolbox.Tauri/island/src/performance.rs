use std::{collections::HashMap, ptr::null_mut, sync::mpsc, time::Duration};
use windows_sys::Win32::{
    Foundation::FILETIME,
    System::{Performance::*, SystemInformation::*, Threading::GetSystemTimes},
};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stats {
    pub loads: [Option<u8>; 3],
    pub uptime: String,
}

fn uptime(minutes: u64) -> String {
    let days = minutes / 1440;
    let hm = format!("{:02}时{:02}分", minutes / 60 % 24, minutes % 60);
    if days == 0 {
        hm
    } else {
        format!("{days}天 {hm}")
    }
}

fn times() -> Option<(u64, u64)> {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let ticks = |v: FILETIME| (u64::from(v.dwHighDateTime) << 32) | u64::from(v.dwLowDateTime);
    Some((ticks(idle), ticks(kernel) + ticks(user)))
}

fn cpu(old: (u64, u64), new: (u64, u64)) -> Option<u8> {
    let total = new.1.checked_sub(old.1)?;
    let used = total.checked_sub(new.0.checked_sub(old.0)?)?;
    (total > 0).then(|| ((used * 100 + total / 2) / total) as u8)
}

struct Gpu(PDH_HQUERY, PDH_HCOUNTER);
impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.0);
        }
    }
}
impl Gpu {
    fn open() -> Option<Self> {
        unsafe {
            let mut q = null_mut();
            if PdhOpenQueryW(std::ptr::null(), 0, &mut q) != 0 {
                return None;
            }
            let mut gpu = Self(q, null_mut());
            if PdhAddEnglishCounterW(
                q,
                windows_sys::w!(r"\GPU Engine(*)\Utilization Percentage"),
                0,
                &mut gpu.1,
            ) != 0
            {
                return None;
            }
            PdhCollectQueryData(q);
            Some(gpu)
        }
    }
    fn load(&self) -> Option<u8> {
        unsafe {
            if PdhCollectQueryData(self.0) != 0 {
                return None;
            }
            let (mut bytes, mut count) = (0, 0);
            if PdhGetFormattedCounterArrayW(
                self.1,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                null_mut(),
            ) != PDH_MORE_DATA
                || bytes > 16 * 1024 * 1024
            {
                return None;
            }
            let mut buf = vec![0u64; (bytes as usize).div_ceil(8)];
            let ptr = buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(self.1, PDH_FMT_DOUBLE, &mut bytes, &mut count, ptr)
                != 0
                || count as usize
                    > buf.len() * 8 / std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>()
            {
                return None;
            }
            // Sum processes on the same physical engine, then use the busiest engine.
            let mut engines = HashMap::new();
            for item in std::slice::from_raw_parts(ptr, count as usize) {
                if item.FmtValue.CStatus > 1 || item.szName.is_null() {
                    continue;
                }
                let name = windows::core::PCWSTR(item.szName).to_string().ok()?;
                let Some((_, key)) = name.split_once("_luid_") else {
                    continue;
                };
                let value = item.FmtValue.Anonymous.doubleValue;
                if value.is_finite() {
                    *engines.entry(key.to_owned()).or_insert(0f64) += value;
                }
            }
            engines
                .into_values()
                .reduce(f64::max)
                .map(|v| v.round().clamp(0., 100.) as u8)
        }
    }
}

pub struct Sampler {
    pub data: mpsc::Receiver<Stats>,
    _stop: mpsc::Sender<()>,
}
impl Sampler {
    pub fn start() -> Option<Self> {
        let (tx, data) = mpsc::sync_channel(1);
        let (stop, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("Island metrics".into())
            .spawn(move || {
                let mut last = times();
                let gpu = Gpu::open();
                loop {
                    let now = times();
                    let mut mem = MEMORYSTATUSEX {
                        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
                        ..Default::default()
                    };
                    let ram = (unsafe { GlobalMemoryStatusEx(&mut mem) } != 0)
                        .then_some(mem.dwMemoryLoad.min(100) as u8);
                    let stats = Stats {
                        loads: [
                            last.zip(now).and_then(|(a, b)| cpu(a, b)),
                            gpu.as_ref().and_then(Gpu::load),
                            ram,
                        ],
                        uptime: uptime(unsafe { GetTickCount64() } / 60000),
                    };
                    last = now;
                    if tx.send(stats).is_err()
                        || !matches!(
                            rx.recv_timeout(Duration::from_secs(1)),
                            Err(mpsc::RecvTimeoutError::Timeout)
                        )
                    {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self { data, _stop: stop })
    }
}

#[test]
fn readings() {
    assert_eq!(uptime(1501), "1天 01时01分");
    assert_eq!(cpu((50, 100), (80, 200)), Some(70));
    assert_eq!(cpu((50, 100), (50, 100)), None);
}
#[test]
#[ignore = "samples local Windows counters"]
fn local_counters() {
    let sample = Sampler::start().unwrap();
    for _ in 0..3 {
        let stats = sample.data.recv_timeout(Duration::from_secs(10)).unwrap();
        println!("{stats:?}");
        assert!(stats.loads[2].is_some());
    }
}
