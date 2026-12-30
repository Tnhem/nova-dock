//! GPU readings for AMD and Intel (and NVIDIA without NVML), from the sources Task Manager uses:
//! performance counters for usage and memory, and the graphics kernel for clock and temperature.

use crate::sensors::Gpu;
use std::collections::HashMap;
use windows::core::{w, PCWSTR};
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Performance::*;

pub struct Generic {
    adapter: u32,
    luid: String, // as written in counter instance names
    vram_total: u64,
    query: PDH_HQUERY,
    usage: PDH_HCOUNTER,
    memory: PDH_HCOUNTER,
}

/// The hardware adapter with the most dedicated memory: (luid, dedicated, shared).
fn best_adapter() -> Option<(LUID, u64, u64)> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut best: Option<(LUID, u64, u64)> = None;
        for i in 0.. {
            let Ok(a) = factory.EnumAdapters1(i) else { break };
            let Ok(d) = a.GetDesc1() else { continue };
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let dedicated = d.DedicatedVideoMemory as u64;
            if best.is_none_or(|b| dedicated > b.1) {
                best = Some((d.AdapterLuid, dedicated, d.SharedSystemMemory as u64));
            }
        }
        best
    }
}

fn counter_array(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
    unsafe {
        let (mut bytes, mut count) = (0u32, 0u32);
        PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None);
        if bytes == 0 {
            return vec![];
        }
        // u64s keep the items aligned; the names are stored after them in the same buffer
        let mut buf = vec![0u64; (bytes as usize).div_ceil(8)];
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, Some(items)) != 0 {
            return vec![];
        }
        std::slice::from_raw_parts(items, count as usize)
            .iter()
            .map(|i| (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.doubleValue))
            .collect()
    }
}

/// Usage is counted per process and engine: add up the processes, then take the busiest 3D engine.
fn busiest(items: &[(String, f64)], luid: &str) -> f64 {
    let mut engines: HashMap<&str, f64> = HashMap::new();
    for (name, v) in items.iter().filter(|(n, _)| n.contains(luid)) {
        let engine = name.find("_eng_").map_or("", |i| &name[i..]);
        *engines.entry(engine).or_default() += v;
    }
    engines.into_values().fold(0.0, f64::max).min(100.0)
}

impl Generic {
    pub fn new() -> Option<Generic> {
        let (luid, dedicated, shared) = best_adapter()?;
        // integrated GPUs only have a small carve-out and live in shared memory
        let integrated = dedicated < 1 << 30;
        let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, ..Default::default() };
        let mut query = PDH_HQUERY::default();
        let (mut usage, mut memory) = (PDH_HCOUNTER::default(), PDH_HCOUNTER::default());
        let mem_path: PCWSTR = if integrated {
            w!(r"\GPU Adapter Memory(*)\Shared Usage")
        } else {
            w!(r"\GPU Adapter Memory(*)\Dedicated Usage")
        };
        unsafe {
            if D3DKMTOpenAdapterFromLuid(&mut open).is_err() {
                open.hAdapter = 0;
            }
            if PdhOpenQueryW(None, 0, &mut query) != 0 {
                return None;
            }
            PdhAddEnglishCounterW(query, w!(r"\GPU Engine(*engtype_3D)\Utilization Percentage"), 0, &mut usage);
            PdhAddEnglishCounterW(query, mem_path, 0, &mut memory);
            PdhCollectQueryData(query);
        }
        Some(Generic {
            adapter: open.hAdapter,
            luid: format!("luid_0x{:08X}_0x{:08X}", luid.HighPart, luid.LowPart),
            vram_total: if integrated { shared } else { dedicated },
            query,
            usage,
            memory,
        })
    }

    fn kernel<T: Default>(&self, kind: KMTQUERYADAPTERINFOTYPE) -> Option<T> {
        if self.adapter == 0 {
            return None;
        }
        let mut data = T::default();
        let mut q = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.adapter,
            Type: kind,
            pPrivateDriverData: &mut data as *mut T as *mut _,
            PrivateDriverDataSize: std::mem::size_of::<T>() as u32,
        };
        unsafe { D3DKMTQueryAdapterInfo(&mut q) }.is_ok().then_some(data)
    }

    pub fn read(&self) -> Option<Gpu> {
        unsafe { PdhCollectQueryData(self.query) };
        let node: Option<D3DKMT_NODE_PERFDATA> = self.kernel(KMTQAITYPE_NODEPERFDATA);
        let perf: Option<D3DKMT_ADAPTER_PERFDATA> = self.kernel(KMTQAITYPE_ADAPTERPERFDATA);
        let vram_used = counter_array(self.memory).iter().filter(|(n, _)| n.contains(&self.luid)).map(|(_, v)| *v).sum::<f64>();
        Some(Gpu {
            usage: busiest(&counter_array(self.usage), &self.luid).round() as u32,
            // drivers that don't report these leave them at 0
            clock: node.map(|n| (n.Frequency / 1_000_000) as u32).filter(|c| *c > 0),
            temp: perf.map(|p| p.Temperature / 10).filter(|t| *t > 0),
            vram_used: vram_used as u64,
            vram_total: self.vram_total,
        })
    }
}

impl Drop for Generic {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
            if self.adapter != 0 {
                let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.adapter });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_adds_processes_and_picks_the_busiest_engine() {
        let i = |n: &str, v| (n.to_string(), v);
        let items = [
            i("pid_1_luid_0x0_0xA_phys_0_eng_0_engtype_3D", 20.0),
            i("pid_2_luid_0x0_0xA_phys_0_eng_0_engtype_3D", 15.0),
            i("pid_1_luid_0x0_0xA_phys_0_eng_7_engtype_3D", 30.0),
            i("pid_1_luid_0x0_0xB_phys_0_eng_0_engtype_3D", 99.0),
        ];
        assert_eq!(busiest(&items, "luid_0x0_0xA_"), 35.0);
        assert_eq!(busiest(&items, "luid_0x0_0xC_"), 0.0);
    }

    /// `cargo test -- --ignored --nocapture`: needs a real GPU; compare the output with Task Manager.
    #[test]
    #[ignore]
    fn read_this_gpu() {
        let g = Generic::new().expect("no hardware GPU");
        std::thread::sleep(std::time::Duration::from_millis(1100));
        println!("generic: {:?}", g.read().unwrap());
        println!("nvml:    {:?}", crate::sensors::nvml_reading());
    }
}
