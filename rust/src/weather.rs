//! Weather from Open-Meteo (free, no key). Only contacted while the weather page is enabled and a place
//! is set; the place name and its coordinates are all that is sent.

use crate::log;
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const REFRESH: Duration = Duration::from_secs(15 * 60);
const RETRY: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Weather {
    pub place: String,
    pub temp: f64,
    pub high: f64,
    pub low: f64,
    pub code: u32, // WMO weather code
    pub day: bool,
}

#[derive(Clone, Default)]
pub enum Report {
    #[default]
    Loading,
    Ready(Weather),
    Failed(String),
}

#[derive(Default)]
struct Shared {
    want: Option<(String, bool)>, // place, fahrenheit
    report: Report,
}

pub struct Client(Arc<Mutex<Shared>>);

pub fn describe(code: u32) -> &'static str {
    match code {
        0 => "Clear",
        1 => "Mostly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 | 48 => "Fog",
        51..=57 => "Drizzle",
        61..=67 => "Rain",
        71..=77 => "Snow",
        80..=82 => "Showers",
        85 | 86 => "Snow showers",
        95..=99 => "Thunderstorm",
        _ => "",
    }
}

fn encode(s: &str) -> String {
    s.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out += &format!("%{b:02X}");
        }
        out
    })
}

/// HTTPS through Windows' own TLS and certificate store. (WinRT's HttpClient refuses this server's
/// connection on some PCs that other programs accept.)
fn get(url: &str) -> anyhow::Result<Value> {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    let agent: ureq::Agent = ureq::Agent::config_builder().tls_config(tls).timeout_global(Some(Duration::from_secs(15))).build().into();
    let text = agent.get(url).call()?.body_mut().read_to_string()?;
    Ok(serde_json::from_str(&text)?)
}

/// First search result that also matches what follows the comma ("Paris, Texas").
fn choose(results: &Value, hint: &str) -> Option<(String, f64, f64)> {
    let hint = hint.trim().to_lowercase();
    results["results"].as_array()?.iter().find_map(|r| {
        let fits = hint.is_empty()
            || ["country", "country_code", "admin1"].iter().any(|k| r[*k].as_str().is_some_and(|v| v.to_lowercase() == hint));
        fits.then(|| Some((r["name"].as_str()?.to_string(), r["latitude"].as_f64()?, r["longitude"].as_f64()?)))?
    })
}

fn locate(place: &str) -> anyhow::Result<(String, f64, f64)> {
    let (name, hint) = place.split_once(',').unwrap_or((place, ""));
    let url = format!("https://geocoding-api.open-meteo.com/v1/search?count=20&name={}", encode(name.trim()));
    choose(&get(&url)?, hint).ok_or_else(|| anyhow::anyhow!("Place not found"))
}

fn parse(v: &Value, place: &str) -> Option<Weather> {
    let (now, day) = (&v["current"], &v["daily"]);
    Some(Weather {
        place: place.to_string(),
        temp: now["temperature_2m"].as_f64()?,
        high: day["temperature_2m_max"][0].as_f64()?,
        low: day["temperature_2m_min"][0].as_f64()?,
        code: now["weather_code"].as_u64()? as u32,
        day: now["is_day"].as_u64() != Some(0),
    })
}

fn forecast(at: &(String, f64, f64), fahrenheit: bool) -> anyhow::Result<Weather> {
    let mut url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}&current=temperature_2m,weather_code,is_day\
         &daily=temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=1",
        at.1, at.2
    );
    if fahrenheit {
        url += "&temperature_unit=fahrenheit";
    }
    parse(&get(&url)?, &at.0).ok_or_else(|| anyhow::anyhow!("Unexpected answer"))
}

impl Client {
    pub fn start() -> Client {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let sh = shared.clone();
        std::thread::spawn(move || {
            let mut have: Option<(String, bool)> = None;
            let mut place: Option<(String, (String, f64, f64))> = None;
            let mut due = Instant::now();
            while Arc::strong_count(&sh) > 1 {
                let want = sh.lock().unwrap().want.clone();
                if let Some(w) = want {
                    if have.as_ref() != Some(&w) || Instant::now() >= due {
                        if place.as_ref().is_none_or(|p| p.0 != w.0) {
                            place = None;
                        }
                        let result = match &place {
                            Some(p) => Ok(p.1.clone()),
                            None => locate(&w.0),
                        }
                        .and_then(|at| {
                            place = Some((w.0.clone(), at.clone()));
                            forecast(&at, w.1)
                        });
                        let changed = have.as_ref() != Some(&w);
                        have = Some(w);
                        let mut s = sh.lock().unwrap();
                        match result {
                            Ok(r) => {
                                s.report = Report::Ready(r);
                                due = Instant::now() + REFRESH;
                            }
                            Err(e) => {
                                log!("weather: {e}");
                                // a short outage keeps showing the last forecast
                                if changed || !matches!(s.report, Report::Ready(_)) {
                                    let unknown = e.to_string() == "Place not found";
                                    s.report = Report::Failed(if unknown { e.to_string() } else { "No connection".into() });
                                }
                                due = Instant::now() + RETRY;
                            }
                        }
                    }
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        Client(shared)
    }

    /// Stop asking (the weather page was turned off).
    pub fn stop(&self) {
        self.0.lock().unwrap().want = None;
    }

    pub fn report(&self, place: &str, fahrenheit: bool) -> Report {
        let mut s = self.0.lock().unwrap();
        let want = Some((place.trim().to_string(), fahrenheit));
        if s.want != want {
            s.want = want;
            s.report = Report::Loading;
        }
        s.report.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn picks_the_place_after_the_comma() {
        let r = json!({"results": [
            {"name": "Paris", "country": "France", "country_code": "FR", "admin1": "Île-de-France", "latitude": 48.9, "longitude": 2.3},
            {"name": "Paris", "country": "United States", "country_code": "US", "admin1": "Texas", "latitude": 33.7, "longitude": -95.6}
        ]});
        assert_eq!(choose(&r, "").unwrap().1, 48.9);
        assert_eq!(choose(&r, " texas").unwrap().1, 33.7);
        assert!(choose(&r, "Spain").is_none());
        assert!(choose(&json!({}), "").is_none());
    }

    #[test]
    fn reads_a_forecast() {
        let v = json!({
            "current": {"temperature_2m": -3.4, "weather_code": 71, "is_day": 0},
            "daily": {"temperature_2m_max": [1.0], "temperature_2m_min": [-6.2]}
        });
        let w = parse(&v, "Oslo").unwrap();
        assert_eq!((w.temp, w.high, w.low, w.day), (-3.4, 1.0, -6.2, false));
        assert_eq!(describe(w.code), "Snow");
        assert!(parse(&json!({"error": true}), "Oslo").is_none());
    }

    #[test]
    fn encodes_place_names() {
        assert_eq!(encode("São Paulo"), "S%C3%A3o%20Paulo");
    }

    /// Needs internet: `cargo test -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn asks_open_meteo() {
        println!("{:?}", locate("Paris, Texas").and_then(|p| forecast(&p, false)).unwrap());
        assert_eq!(locate("Zzqxxqzz").unwrap_err().to_string(), "Place not found");
    }
}
