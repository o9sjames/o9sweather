mod render;

use chrono::{FixedOffset, Utc};
use reqwest::blocking::Client;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::Path;
use std::time::Duration;

struct District {
    key: &'static str,
    name: &'static str,
    station_keywords: &'static [&'static str],
    lat: f64,
    lon: f64,
}

const DISTRICTS: &[District] = &[
    District {
        key: "guanyin",
        name: "觀音區",
        station_keywords: &["觀音", "新屋"],
        lat: 25.0365,
        lon: 121.0822,
    },
    District {
        key: "dayuan",
        name: "大園區",
        station_keywords: &["大園", "桃園農改"],
        lat: 25.0644,
        lon: 121.2022,
    },
];

const MAPS: &[(&str, &str)] = &[
    ("radar.png", "https://www.cwa.gov.tw/Data/radar/CV1_TW_1000.png"),
    (
        "satellite.jpg",
        "https://cwaopendata.s3.ap-northeast-1.amazonaws.com/Observation/O-B0032-001.jpg",
    ),
    (
        "satellite_ir.jpg",
        "https://cwaopendata.s3.ap-northeast-1.amazonaws.com/Observation/O-B0032-003.jpg",
    ),
];

fn compass_to_deg(dir: &str) -> Option<f64> {
    match dir.trim() {
        "偏北風" | "北風" => Some(0.0),
        "北北東風" | "東北偏北風" => Some(22.5),
        "東北風" => Some(45.0),
        "東北偏東風" => Some(67.5),
        "偏東風" | "東風" => Some(90.0),
        "東南偏東風" => Some(112.5),
        "東南風" => Some(135.0),
        "東南偏南風" => Some(157.5),
        "偏南風" | "南風" => Some(180.0),
        "西南偏南風" => Some(202.5),
        "西南風" => Some(225.0),
        "西南偏西風" => Some(247.5),
        "偏西風" | "西風" => Some(270.0),
        "西北偏西風" => Some(292.5),
        "西北風" => Some(315.0),
        "西北偏北風" => Some(337.5),
        _ => None,
    }
}

/// Case-insensitive lookup in a JSON object.
fn get_ci<'a>(val: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    let obj = val.as_object()?;
    for &k in keys {
        if let Some(v) = obj.get(k) {
            return Some(v);
        }
        let kl = k.to_lowercase();
        for (actual_k, v) in obj {
            if actual_k.to_lowercase() == kl {
                return Some(v);
            }
        }
    }
    None
}

fn safe_f64(val: Option<&Value>) -> Option<f64> {
    let v = val?;
    let f = if let Some(n) = v.as_f64() {
        Some(n)
    } else if let Some(s) = v.as_str() {
        s.trim().parse::<f64>().ok()
    } else {
        None
    }?;
    // CWA uses -99 for missing observations
    if f < -90.0 {
        None
    } else {
        Some(f)
    }
}

fn fetch_json(client: &Client, url: &str) -> Result<Value, String> {
    let resp = client
        .get(url)
        .send()
        .map_err(|e| format!("request error: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    resp.json::<Value>()
        .map_err(|e| format!("json parse error: {e}"))
}

fn download_file(client: &Client, url: &str, dest: &Path) -> Result<(), String> {
    let resp = client
        .get(url)
        .send()
        .map_err(|e| format!("request error: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let bytes = resp
        .bytes()
        .map_err(|e| format!("read bytes error: {e}"))?;
    fs::write(dest, &bytes).map_err(|e| format!("write error: {e}"))
}

fn fetch_open_meteo(client: &Client, lat: f64, lon: f64) -> Result<Value, String> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}\
        &current=temperature_2m,relative_humidity_2m,apparent_temperature,weather_code,wind_speed_10m,wind_direction_10m\
        &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,wind_speed_10m_max,wind_direction_10m_dominant\
        &timezone=Asia%2FTaipei&forecast_days=7"
    );
    fetch_json(client, &url)
}

fn apply_cwa_observation(
    client: &Client,
    cwa_key: &str,
    cities: &mut Map<String, Value>,
) -> Result<(), String> {
    let url = format!(
        "https://opendata.cwa.gov.tw/api/v1/rest/datastore/O-A0001-001?Authorization={cwa_key}"
    );
    let data = fetch_json(client, &url)?;
    let stations = get_ci(&data, &["records"])
        .and_then(|r| get_ci(r, &["Station", "station"]))
        .and_then(|s| s.as_array())
        .ok_or_else(|| "missing Station array in O-A0001-001".to_string())?;

    for d in DISTRICTS {
        let Some(city_obj) = cities.get_mut(d.key).and_then(|v| v.as_object_mut()) else {
            continue;
        };

        let mut matched: Option<(&Value, &str)> = None;
        'outer: for &kw in d.station_keywords {
            for st in stations {
                if let Some(st_name) = get_ci(st, &["StationName", "stationName"]).and_then(|v| v.as_str()) {
                    if st_name.contains(kw) {
                        matched = Some((st, st_name));
                        break 'outer;
                    }
                }
            }
        }

        let Some((st, st_name)) = matched else {
            continue;
        };
        let Some(obs) = get_ci(st, &["WeatherElement", "weatherElement"]) else {
            continue;
        };

        let cur = city_obj
            .entry("current")
            .or_insert_with(|| json!({}))
            .as_object_mut();
        let Some(cur_map) = cur else {
            continue;
        };

        if let Some(temp) = safe_f64(get_ci(obs, &["AirTemperature", "airTemperature"])) {
            cur_map.insert("temperature_2m".to_string(), json!(temp));
        }
        if let Some(hum) = safe_f64(get_ci(obs, &["RelativeHumidity", "relativeHumidity"])) {
            cur_map.insert("relative_humidity_2m".to_string(), json!(hum));
        }
        if let Some(wdir) = safe_f64(get_ci(obs, &["WindDirection", "windDirection"])) {
            cur_map.insert("wind_direction_10m".to_string(), json!(wdir));
        }
        if let Some(wspd_ms) = safe_f64(get_ci(obs, &["WindSpeed", "windSpeed"])) {
            let kmh = (wspd_ms * 3.6 * 10.0).round() / 10.0;
            cur_map.insert("wind_speed_10m".to_string(), json!(kmh));
        }
        println!("Applied CWA observation for {} ({})", d.key, st_name);
    }
    Ok(())
}

#[derive(Default)]
struct DayAgg {
    max_t: Option<f64>,
    min_t: Option<f64>,
    pop: Option<f64>,
    wdir: Option<f64>,
    wspd: Option<f64>,
}

fn apply_cwa_weekly(
    client: &Client,
    cwa_key: &str,
    cities: &mut Map<String, Value>,
) -> Result<(), String> {
    let url = format!(
        "https://opendata.cwa.gov.tw/api/v1/rest/datastore/F-D0047-007?Authorization={cwa_key}"
    );
    let data = fetch_json(client, &url)?;
    let locations_wrap = get_ci(&data, &["records"])
        .and_then(|r| get_ci(r, &["Locations", "locations"]))
        .and_then(|l| l.as_array())
        .and_then(|arr| arr.first())
        .ok_or_else(|| "missing Locations in F-D0047-007".to_string())?;

    let townships = get_ci(locations_wrap, &["Location", "location"])
        .and_then(|l| l.as_array())
        .ok_or_else(|| "missing Location array in F-D0047-007".to_string())?;

    for d in DISTRICTS {
        let Some(city_obj) = cities.get_mut(d.key).and_then(|v| v.as_object_mut()) else {
            continue;
        };
        let Some(daily) = city_obj.get_mut("daily").and_then(|v| v.as_object_mut()) else {
            continue;
        };
        let dates: Vec<String> = daily
            .get("time")
            .and_then(|t| t.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        if dates.is_empty() {
            continue;
        }

        let town = townships.iter().find(|t| {
            get_ci(t, &["LocationName", "locationName"]).and_then(|v| v.as_str()) == Some(d.name)
        });
        let Some(town_val) = town else {
            continue;
        };
        let Some(elements) =
            get_ci(town_val, &["WeatherElement", "weatherElement"]).and_then(|e| e.as_array())
        else {
            continue;
        };

        let mut by_date: HashMap<String, DayAgg> = dates
            .iter()
            .map(|dt| (dt.clone(), DayAgg::default()))
            .collect();

        for el in elements {
            let el_name = get_ci(el, &["ElementName", "elementName"])
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let Some(times) = get_ci(el, &["Time", "time"]).and_then(|t| t.as_array()) else {
                continue;
            };

            for t_entry in times {
                let start_str = get_ci(t_entry, &["StartTime", "startTime", "DataTime", "dataTime"])
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let date_part: String = start_str.chars().take(10).collect();
                let Some(agg) = by_date.get_mut(&date_part) else {
                    continue;
                };

                let vals = get_ci(t_entry, &["ElementValue", "elementValue"]);
                let v_obj = match vals.and_then(|v| v.as_array()) {
                    Some(arr) => arr.first(),
                    None => vals,
                };
                let Some(v_obj) = v_obj else {
                    continue;
                };

                if el_name.contains("最高溫度") {
                    if let Some(v) = safe_f64(get_ci(v_obj, &["MaxTemperature", "value"])) {
                        agg.max_t = Some(agg.max_t.map_or(v, |prev| prev.max(v)));
                    }
                } else if el_name.contains("最低溫度") {
                    if let Some(v) = safe_f64(get_ci(v_obj, &["MinTemperature", "value"])) {
                        agg.min_t = Some(agg.min_t.map_or(v, |prev| prev.min(v)));
                    }
                } else if el_name.contains("降雨機率") {
                    if let Some(v) = safe_f64(get_ci(v_obj, &["ProbabilityOfPrecipitation", "value"])) {
                        agg.pop = Some(agg.pop.map_or(v, |prev| prev.max(v)));
                    }
                } else if el_name == "風向" {
                    if let Some(w_txt) = get_ci(v_obj, &["WindDirection", "value"]).and_then(|v| v.as_str()) {
                        if let Some(deg) = compass_to_deg(w_txt) {
                            agg.wdir = Some(deg);
                        }
                    }
                } else if el_name == "風速" {
                    if let Some(w_ms) = safe_f64(get_ci(v_obj, &["WindSpeed", "value"])) {
                        let kmh = (w_ms * 3.6 * 10.0).round() / 10.0;
                        agg.wspd = Some(agg.wspd.map_or(kmh, |prev| prev.max(kmh)));
                    }
                }
            }
        }

        for (idx, dt) in dates.iter().enumerate() {
            let Some(agg) = by_date.get(dt) else {
                continue;
            };
            if let (Some(v), Some(arr)) = (agg.max_t, daily.get_mut("temperature_2m_max").and_then(|x| x.as_array_mut())) {
                if idx < arr.len() { arr[idx] = json!(v); }
            }
            if let (Some(v), Some(arr)) = (agg.min_t, daily.get_mut("temperature_2m_min").and_then(|x| x.as_array_mut())) {
                if idx < arr.len() { arr[idx] = json!(v); }
            }
            if let (Some(v), Some(arr)) = (agg.pop, daily.get_mut("precipitation_probability_max").and_then(|x| x.as_array_mut())) {
                if idx < arr.len() { arr[idx] = json!(v); }
            }
            if let (Some(v), Some(arr)) = (agg.wdir, daily.get_mut("wind_direction_10m_dominant").and_then(|x| x.as_array_mut())) {
                if idx < arr.len() { arr[idx] = json!(v); }
            }
            if let (Some(v), Some(arr)) = (agg.wspd, daily.get_mut("wind_speed_10m_max").and_then(|x| x.as_array_mut())) {
                if idx < arr.len() { arr[idx] = json!(v); }
            }
        }
        println!("Applied CWA weekly forecast for {} ({})", d.key, d.name);
    }
    Ok(())
}

fn main() {
    let client = Client::builder()
        .user_agent("KoboWeatherDashboard/1.0")
        .timeout(Duration::from_secs(30))
        .build()
        .expect("failed to build HTTP client");

    let data_dir = Path::new("docs/data");
    let assets_dir = Path::new("docs/assets");
    fs::create_dir_all(data_dir).expect("failed to create docs/data");
    fs::create_dir_all(assets_dir).expect("failed to create docs/assets");

    let tz = FixedOffset::east_opt(8 * 3600).unwrap();
    let now_str = Utc::now().with_timezone(&tz).format("%Y-%m-%d %H:%M").to_string();

    let mut cities = Map::new();
    for d in DISTRICTS {
        match fetch_open_meteo(&client, d.lat, d.lon) {
            Ok(val) => {
                cities.insert(d.key.to_string(), val);
                println!("Fetched Open-Meteo base data for {}", d.key);
            }
            Err(e) => eprintln!("Failed Open-Meteo for {}: {}", d.key, e),
        }
    }

    let cwa_key = env::var("CWA_API_KEY").unwrap_or_default();
    let cwa_key = cwa_key.trim();
    if !cwa_key.is_empty() {
        if let Err(e) = apply_cwa_observation(&client, cwa_key, &mut cities) {
            eprintln!("CWA observation fetch failed (using base data): {e}");
        }
        if let Err(e) = apply_cwa_weekly(&client, cwa_key, &mut cities) {
            eprintln!("CWA weekly forecast fetch failed (using base data): {e}");
        }
    } else {
        println!("CWA_API_KEY not set; using Open-Meteo data.");
    }

    let result = json!({
        "updated_at": now_str,
        "cities": Value::Object(cities),
    });

    let weather_path = data_dir.join("weather.json");
    let pretty = serde_json::to_string_pretty(&result).expect("failed to serialize weather.json");
    fs::write(&weather_path, pretty).expect("failed to write weather.json");

    for &(filename, url) in MAPS {
        let dest = assets_dir.join(filename);
        match download_file(&client, url, &dest) {
            Ok(()) => println!("Downloaded {filename}"),
            Err(e) => eprintln!("Failed to download {filename}: {e}"),
        }
    }

    let radar_path = assets_dir.join("radar.png");
    for d in DISTRICTS {
        if let Some(city_val) = result["cities"].get(d.key) {
            let out_img = assets_dir.join(format!("kobo-{}.png", d.key));
            match render::render_kobo_dashboard(d.name, &now_str, city_val, &radar_path, &out_img) {
                Ok(()) => println!("Rendered Kobo dashboard: {}", out_img.display()),
                Err(e) => eprintln!("Failed to render Kobo dashboard for {}: {e}", d.key),
            }
        }
    }
}
