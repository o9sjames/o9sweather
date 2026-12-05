//! Kobo 與手機／iPad 天氣看板資料更新程式。
//! 負責向 Open-Meteo 與中央氣象署開放資料平台擷取大園區即時觀測與未來七天預報，
//! 輸出 JSON 資料並呼叫繪圖模組產出 Kobo 專用的 1072x1448 PNG 看板圖。

mod render;

use chrono::{FixedOffset, Utc};
use reqwest::blocking::Client;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::Path;
use std::time::Duration;

/// 定義目標行政區的名稱、氣象署測站比對關鍵字與經緯度座標。
struct DistrictConfig {
    /// 輸出 JSON 與檔名使用的英文鍵值。
    key: &'static str,
    /// 鄉鎮市區中文名稱（用於比對 CWA 預報資料）。
    name: &'static str,
    /// 自動氣象站名稱比對關鍵字（依優先順序排列）。
    station_keywords: &'static [&'static str],
    /// 行政區中心緯度。
    latitude: f64,
    /// 行政區中心經度。
    longitude: f64,
}

/// 目前專注追蹤的目標行政區清單（桃園市大園區）。
const TARGET_DISTRICTS: &[DistrictConfig] = &[DistrictConfig {
    key: "dayuan",
    name: "大園區",
    station_keywords: &["大園", "桃園農改"],
    latitude: 25.0644,
    longitude: 121.2022,
}];

/// 將中央氣象署的中文風向敘述轉換為氣象學角度（0°～360°）。
fn compass_to_degrees(direction_text: &str) -> Option<f64> {
    // 依氣象署常見 16 方位與偏風敘述對應至標準羅盤角度。
    match direction_text.trim() {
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

/// 以不分大小寫的方式從 JSON 物件中依序查找符合的欄位值。
/// 中央氣象署 API 在不同版本中常混用 PascalCase 與 camelCase，故需兼容查詢。
fn get_field_case_insensitive<'a>(json_value: &'a Value, candidate_keys: &[&str]) -> Option<&'a Value> {
    let json_object = json_value.as_object()?;

    // 先嘗試精確比對，減少不必要的字串小寫轉換配置。
    for &candidate_key in candidate_keys {
        if let Some(matched_value) = json_object.get(candidate_key) {
            return Some(matched_value);
        }
        let lowercase_candidate = candidate_key.to_lowercase();
        for (actual_key, actual_value) in json_object {
            if actual_key.to_lowercase() == lowercase_candidate {
                return Some(actual_value);
            }
        }
    }
    None
}

/// 安全解析 JSON 數值或數字字串為 `f64`，並過濾氣象署代表缺值的異常負數（如 -99）。
fn parse_valid_f64(maybe_value: Option<&Value>) -> Option<f64> {
    let json_value = maybe_value?;

    // 支援數值型別與字串型別的數字解析。
    let parsed_number = if let Some(number) = json_value.as_f64() {
        Some(number)
    } else if let Some(text) = json_value.as_str() {
        text.trim().parse::<f64>().ok()
    } else {
        None
    }?;

    // 中央氣象署慣用 -99 或 -999 表示測站缺測，予以過濾。
    if parsed_number < -90.0 {
        None
    } else {
        Some(parsed_number)
    }
}

/// 發送 HTTP GET 請求並將回應主體解析為 `serde_json::Value`。
fn fetch_json(http_client: &Client, request_url: &str) -> Result<Value, String> {
    // 執行同步 HTTP 請求並檢查狀態碼是否成功。
    let response = http_client
        .get(request_url)
        .send()
        .map_err(|err| format!("HTTP 請求失敗: {err}"))?;
    if !response.status().is_success() {
        return Err(format!("HTTP 回應錯誤狀態碼: {}", response.status()));
    }

    // 將回應 JSON 反序列化為動態 Value 結構。
    response
        .json::<Value>()
        .map_err(|err| format!("JSON 解析失敗: {err}"))
}

/// 向 Open-Meteo API 擷取指定座標的即時天氣與未來七天預報（含日出／日沒）。
fn fetch_open_meteo_forecast(
    http_client: &Client,
    latitude: f64,
    longitude: f64,
) -> Result<Value, String> {
    // 組合包含即時觀測與七日預報欄位的 Open-Meteo 請求網址。
    let forecast_url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={latitude}&longitude={longitude}\
        &current=temperature_2m,relative_humidity_2m,apparent_temperature,weather_code,wind_speed_10m,wind_direction_10m\
        &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,wind_speed_10m_max,wind_direction_10m_dominant,sunrise,sunset\
        &timezone=Asia%2FTaipei&forecast_days=7"
    );
    fetch_json(http_client, &forecast_url)
}

/// 向中央氣象署 O-A0001-001 取得自動氣象站即時觀測，覆寫基礎資料中的實測欄位。
fn apply_cwa_observation(
    http_client: &Client,
    cwa_api_key: &str,
    cities_map: &mut Map<String, Value>,
) -> Result<(), String> {
    // 呼叫氣象署自動氣象站即時觀測資料集。
    let observation_url = format!(
        "https://opendata.cwa.gov.tw/api/v1/rest/datastore/O-A0001-001?Authorization={cwa_api_key}"
    );
    let response_json = fetch_json(http_client, &observation_url)?;
    let station_list = get_field_case_insensitive(&response_json, &["records"])
        .and_then(|records| get_field_case_insensitive(records, &["Station", "station"]))
        .and_then(Value::as_array)
        .ok_or_else(|| "O-A0001-001 回應中缺少 Station 陣列".to_string())?;

    // 逐一為目標行政區尋找最優先匹配的測站實測值。
    for district in TARGET_DISTRICTS {
        let Some(city_object) = cities_map
            .get_mut(district.key)
            .and_then(Value::as_object_mut)
        else {
            continue;
        };

        // 依關鍵字優先順序搜尋第一個符合名稱的測站。
        let matched_station = district.station_keywords.iter().find_map(|&keyword| {
            station_list.iter().find_map(|station| {
                let station_name =
                    get_field_case_insensitive(station, &["StationName", "stationName"])
                        .and_then(Value::as_str)?;
                station_name
                    .contains(keyword)
                    .then_some((station, station_name))
            })
        });

        let Some((station_value, station_name)) = matched_station else {
            continue;
        };
        let Some(weather_element) =
            get_field_case_insensitive(station_value, &["WeatherElement", "weatherElement"])
        else {
            continue;
        };

        let Some(current_object) = city_object
            .entry("current")
            .or_insert_with(|| json!({}))
            .as_object_mut()
        else {
            continue;
        };

        // 將氣象署即時氣溫、濕度、風向與風速（m/s 轉 km/h）寫入 current 區塊。
        if let Some(air_temp) =
            parse_valid_f64(get_field_case_insensitive(weather_element, &["AirTemperature", "airTemperature"]))
        {
            current_object.insert("temperature_2m".to_string(), json!(air_temp));
        }
        if let Some(relative_humidity) =
            parse_valid_f64(get_field_case_insensitive(weather_element, &["RelativeHumidity", "relativeHumidity"]))
        {
            current_object.insert("relative_humidity_2m".to_string(), json!(relative_humidity));
        }
        if let Some(wind_direction) =
            parse_valid_f64(get_field_case_insensitive(weather_element, &["WindDirection", "windDirection"]))
        {
            current_object.insert("wind_direction_10m".to_string(), json!(wind_direction));
        }
        if let Some(wind_speed_ms) =
            parse_valid_f64(get_field_case_insensitive(weather_element, &["WindSpeed", "windSpeed"]))
        {
            let wind_speed_kmh = (wind_speed_ms * 3.6 * 10.0).round() / 10.0;
            current_object.insert("wind_speed_10m".to_string(), json!(wind_speed_kmh));
        }
        println!("已套用氣象署即時觀測：{} ({})", district.key, station_name);
    }
    Ok(())
}

/// 暫存單日多時段氣象署預報資料彙總後的極值與代表值。
#[derive(Default)]
struct DailyForecastAggregation {
    /// 當日最高氣溫（°C）。
    max_temp: Option<f64>,
    /// 當日最低氣溫（°C）。
    min_temp: Option<f64>,
    /// 當日最大降雨機率（%）。
    precipitation_prob: Option<f64>,
    /// 當日代表風向角度（°）。
    wind_direction_deg: Option<f64>,
    /// 當日最大風速（km/h）。
    wind_speed_kmh: Option<f64>,
}

/// 向中央氣象署 F-D0047-007 取得桃園市鄉鎮未來一週預報，覆寫基礎每日預報數值。
fn apply_cwa_weekly_forecast(
    http_client: &Client,
    cwa_api_key: &str,
    cities_map: &mut Map<String, Value>,
) -> Result<(), String> {
    // 呼叫桃園市鄉鎮未來 1 週天氣預報資料集。
    let weekly_url = format!(
        "https://opendata.cwa.gov.tw/api/v1/rest/datastore/F-D0047-007?Authorization={cwa_api_key}"
    );
    let response_json = fetch_json(http_client, &weekly_url)?;
    let first_location_group = get_field_case_insensitive(&response_json, &["records"])
        .and_then(|records| get_field_case_insensitive(records, &["Locations", "locations"]))
        .and_then(Value::as_array)
        .and_then(|groups| groups.first())
        .ok_or_else(|| "F-D0047-007 回應中缺少 Locations 陣列".to_string())?;

    let township_list =
        get_field_case_insensitive(first_location_group, &["Location", "location"])
            .and_then(Value::as_array)
            .ok_or_else(|| "F-D0047-007 回應中缺少 Location 陣列".to_string())?;

    // 逐區比對鄉鎮名稱並彙總每日極值。
    for district in TARGET_DISTRICTS {
        let Some(city_object) = cities_map
            .get_mut(district.key)
            .and_then(Value::as_object_mut)
        else {
            continue;
        };
        let Some(daily_object) = city_object.get_mut("daily").and_then(Value::as_object_mut) else {
            continue;
        };

        // 先複製日期索引清單以解除對 daily_object 的借用衝突。
        let forecast_dates: Vec<String> = daily_object
            .get("time")
            .and_then(Value::as_array)
            .map(|date_array| {
                date_array
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        if forecast_dates.is_empty() {
            continue;
        }

        let Some(matched_township) = township_list.iter().find(|township| {
            get_field_case_insensitive(township, &["LocationName", "locationName"])
                .and_then(Value::as_str)
                == Some(district.name)
        }) else {
            continue;
        };

        let Some(element_list) =
            get_field_case_insensitive(matched_township, &["WeatherElement", "weatherElement"])
                .and_then(Value::as_array)
        else {
            continue;
        };

        // 建立以 YYYY-MM-DD 為鍵的每日彙總表。
        let mut daily_aggregations: HashMap<&str, DailyForecastAggregation> = forecast_dates
            .iter()
            .map(|date_str| (date_str.as_str(), DailyForecastAggregation::default()))
            .collect();

        // 走訪各氣象要素與時段，合併同一天的最高溫、最低溫、降雨機率與風場。
        for element in element_list {
            let element_name =
                get_field_case_insensitive(element, &["ElementName", "elementName"])
                    .and_then(Value::as_str)
                    .unwrap_or("");
            let Some(time_entries) =
                get_field_case_insensitive(element, &["Time", "time"]).and_then(Value::as_array)
            else {
                continue;
            };

            for time_entry in time_entries {
                let start_time_str = get_field_case_insensitive(
                    time_entry,
                    &["StartTime", "startTime", "DataTime", "dataTime"],
                )
                .and_then(Value::as_str)
                .unwrap_or("");
                let Some(date_key) = start_time_str.get(..10) else {
                    continue;
                };
                let Some(aggregation) = daily_aggregations.get_mut(date_key) else {
                    continue;
                };

                let element_values =
                    get_field_case_insensitive(time_entry, &["ElementValue", "elementValue"]);
                let first_value_obj = match element_values.and_then(Value::as_array) {
                    Some(array) => array.first(),
                    None => element_values,
                };
                let Some(value_obj) = first_value_obj else {
                    continue;
                };

                // 依要素名稱分類更新當日統計值。
                if element_name.contains("最高溫度") {
                    if let Some(temp_max) =
                        parse_valid_f64(get_field_case_insensitive(value_obj, &["MaxTemperature", "value"]))
                    {
                        aggregation.max_temp =
                            Some(aggregation.max_temp.map_or(temp_max, |prev| prev.max(temp_max)));
                    }
                } else if element_name.contains("最低溫度") {
                    if let Some(temp_min) =
                        parse_valid_f64(get_field_case_insensitive(value_obj, &["MinTemperature", "value"]))
                    {
                        aggregation.min_temp =
                            Some(aggregation.min_temp.map_or(temp_min, |prev| prev.min(temp_min)));
                    }
                } else if element_name.contains("降雨機率") {
                    if let Some(pop_value) = parse_valid_f64(get_field_case_insensitive(
                        value_obj,
                        &["ProbabilityOfPrecipitation", "value"],
                    )) {
                        aggregation.precipitation_prob = Some(
                            aggregation
                                .precipitation_prob
                                .map_or(pop_value, |prev| prev.max(pop_value)),
                        );
                    }
                } else if element_name == "風向" {
                    if let Some(wind_text) =
                        get_field_case_insensitive(value_obj, &["WindDirection", "value"])
                            .and_then(Value::as_str)
                    {
                        if let Some(wind_deg) = compass_to_degrees(wind_text) {
                            aggregation.wind_direction_deg = Some(wind_deg);
                        }
                    }
                } else if element_name == "風速" {
                    if let Some(wind_ms) =
                        parse_valid_f64(get_field_case_insensitive(value_obj, &["WindSpeed", "value"]))
                    {
                        let wind_kmh = (wind_ms * 3.6 * 10.0).round() / 10.0;
                        aggregation.wind_speed_kmh = Some(
                            aggregation
                                .wind_speed_kmh
                                .map_or(wind_kmh, |prev| prev.max(wind_kmh)),
                        );
                    }
                }
            }
        }

        // 將彙總後的氣象署預報資料寫回 daily 陣列對應日期位置。
        for (day_index, date_str) in forecast_dates.iter().enumerate() {
            let Some(aggregation) = daily_aggregations.get(date_str.as_str()) else {
                continue;
            };
            if let (Some(value), Some(target_array)) = (
                aggregation.max_temp,
                daily_object
                    .get_mut("temperature_2m_max")
                    .and_then(Value::as_array_mut),
            ) {
                if let Some(slot) = target_array.get_mut(day_index) {
                    *slot = json!(value);
                }
            }
            if let (Some(value), Some(target_array)) = (
                aggregation.min_temp,
                daily_object
                    .get_mut("temperature_2m_min")
                    .and_then(Value::as_array_mut),
            ) {
                if let Some(slot) = target_array.get_mut(day_index) {
                    *slot = json!(value);
                }
            }
            if let (Some(value), Some(target_array)) = (
                aggregation.precipitation_prob,
                daily_object
                    .get_mut("precipitation_probability_max")
                    .and_then(Value::as_array_mut),
            ) {
                if let Some(slot) = target_array.get_mut(day_index) {
                    *slot = json!(value);
                }
            }
            if let (Some(value), Some(target_array)) = (
                aggregation.wind_direction_deg,
                daily_object
                    .get_mut("wind_direction_10m_dominant")
                    .and_then(Value::as_array_mut),
            ) {
                if let Some(slot) = target_array.get_mut(day_index) {
                    *slot = json!(value);
                }
            }
            if let (Some(value), Some(target_array)) = (
                aggregation.wind_speed_kmh,
                daily_object
                    .get_mut("wind_speed_10m_max")
                    .and_then(Value::as_array_mut),
            ) {
                if let Some(slot) = target_array.get_mut(day_index) {
                    *slot = json!(value);
                }
            }
        }
        println!(
            "已套用氣象署一週預報：{} ({})",
            district.key, district.name
        );
    }
    Ok(())
}

/// 執行天氣資料抓取、JSON 寫入與 Kobo 看板圖渲染主流程。
fn run() -> Result<(), String> {
    // 建立共用 HTTP 客戶端並設定合理逾時時間。
    let http_client = Client::builder()
        .user_agent("KoboWeatherDashboard/1.0")
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|err| format!("建立 HTTP 客戶端失敗: {err}"))?;

    // 確保輸出 JSON 與 PNG 的目標目錄存在。
    let data_dir = Path::new("docs/data");
    let assets_dir = Path::new("docs/assets");
    fs::create_dir_all(data_dir).map_err(|err| format!("建立 docs/data 目錄失敗: {err}"))?;
    fs::create_dir_all(assets_dir).map_err(|err| format!("建立 docs/assets 目錄失敗: {err}"))?;

    // 取得台灣標準時間（UTC+8）作為更新時間戳記。
    let taipei_offset = FixedOffset::east_opt(8 * 3600)
        .ok_or_else(|| "無法建立 UTC+8 時區偏移".to_string())?;
    let updated_timestamp = Utc::now()
        .with_timezone(&taipei_offset)
        .format("%Y-%m-%d %H:%M")
        .to_string();

    // 先向 Open-Meteo 取得完整七日預報與日出日沒作為基礎資料。
    let mut cities_map = Map::new();
    for district in TARGET_DISTRICTS {
        match fetch_open_meteo_forecast(&http_client, district.latitude, district.longitude) {
            Ok(forecast_value) => {
                cities_map.insert(district.key.to_string(), forecast_value);
                println!("已取得 Open-Meteo 基礎資料：{}", district.key);
            }
            Err(err) => eprintln!("取得 Open-Meteo 資料失敗 ({}): {}", district.key, err),
        }
    }

    // 若環境變數有設定 CWA_API_KEY，則以中央氣象署實測與預報資料覆寫提升準確度。
    let cwa_api_key = env::var("CWA_API_KEY").unwrap_or_default();
    let trimmed_cwa_key = cwa_api_key.trim();
    if !trimmed_cwa_key.is_empty() {
        if let Err(err) = apply_cwa_observation(&http_client, trimmed_cwa_key, &mut cities_map) {
            eprintln!("氣象署即時觀測更新失敗（保留基礎資料）: {err}");
        }
        if let Err(err) = apply_cwa_weekly_forecast(&http_client, trimmed_cwa_key, &mut cities_map)
        {
            eprintln!("氣象署一週預報更新失敗（保留基礎資料）: {err}");
        }
    } else {
        println!("未設定 CWA_API_KEY，僅使用 Open-Meteo 資料。");
    }

    // 將整合後的天氣資料寫入 docs/data/weather.json 供網頁端讀取。
    let output_payload = json!({
        "updated_at": updated_timestamp,
        "cities": Value::Object(cities_map),
    });
    let weather_json_path = data_dir.join("weather.json");
    let serialized_json = serde_json::to_string_pretty(&output_payload)
        .map_err(|err| format!("序列化 weather.json 失敗: {err}"))?;
    fs::write(&weather_json_path, serialized_json)
        .map_err(|err| format!("寫入 weather.json 失敗: {err}"))?;

    // 依序為每個目標行政區繪製 Kobo 1072x1448 看板圖片。
    for district in TARGET_DISTRICTS {
        if let Some(city_value) = output_payload["cities"].get(district.key) {
            let output_image_path = assets_dir.join(format!("kobo-{}.png", district.key));
            match render::render_kobo_dashboard(
                district.name,
                &updated_timestamp,
                city_value,
                &output_image_path,
            ) {
                Ok(()) => println!("已產出 Kobo 看板圖：{}", output_image_path.display()),
                Err(err) => eprintln!("產出 Kobo 看板圖失敗 ({}): {err}", district.key),
            }
        }
    }

    Ok(())
}

/// 程式進入點：呼叫 `run()` 並在發生致命錯誤時以非零狀態碼結束。
fn main() {
    // 避免在正式流程使用 panic/unwrap，統一回報錯誤訊息後結束。
    if let Err(err) = run() {
        eprintln!("執行失敗：{err}");
        std::process::exit(1);
    }
}
