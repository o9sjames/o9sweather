//! Weather data updater for Kobo and mobile/iPad dashboards.
//! Fetches current observations and 7-day forecasts for Dayuan, Taoyuan
//! from Open-Meteo and Taiwan CWA OpenData, writes JSON, and renders
//! the 1072x1448 Kobo E-Ink dashboard PNG.

mod render;

use chrono::{FixedOffset, Utc};
use reqwest::blocking::Client;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::Path;
use std::time::Duration;

/// Configuration for a target district, including CWA station matching keywords and coordinates.
struct DistrictConfig {
    /// Key used in output JSON and generated image filenames.
    key: &'static str,
    /// Traditional Chinese township name used to match CWA forecast records.
    name: &'static str,
    /// Station name keywords ordered by matching priority.
    station_keywords: &'static [&'static str],
    /// District center latitude.
    latitude: f64,
    /// District center longitude.
    longitude: f64,
}

/// Target districts tracked by this dashboard (Dayuan District, Taoyuan).
const TARGET_DISTRICTS: &[DistrictConfig] = &[DistrictConfig {
    key: "dayuan",
    name: "大園區",
    station_keywords: &["大園", "桃園農改"],
    latitude: 25.0644,
    longitude: 121.2022,
}];

/// Converts CWA Traditional Chinese compass descriptions into meteorological degrees (0-360).
fn compass_to_degrees(direction_text: &str) -> Option<f64> {
    // Map standard 16-point compass descriptions to numeric angles.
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

/// Looks up a field in a JSON object using case-insensitive candidate keys.
/// CWA API responses vary between PascalCase and camelCase across dataset versions.
fn get_field_case_insensitive<'a>(
    json_value: &'a Value,
    candidate_keys: &[&str],
) -> Option<&'a Value> {
    let json_object = json_value.as_object()?;

    // Check exact match first before allocating lowercase strings.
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

/// Parses a JSON number or numeric string into `f64`, filtering out CWA missing-value sentinels (-99).
fn parse_valid_f64(maybe_value: Option<&Value>) -> Option<f64> {
    let json_value = maybe_value?;

    // Support both numeric and string-encoded JSON fields.
    let parsed_number = if let Some(number) = json_value.as_f64() {
        Some(number)
    } else if let Some(text) = json_value.as_str() {
        text.trim().parse::<f64>().ok()
    } else {
        None
    }?;

    // CWA uses -99 or -999 to indicate missing sensor readings.
    if parsed_number < -90.0 {
        None
    } else {
        Some(parsed_number)
    }
}

/// Sends a blocking HTTP GET request and deserializes the JSON response body.
fn fetch_json(http_client: &Client, request_url: &str) -> Result<Value, String> {
    // Perform HTTP GET and verify a successful status code.
    let response = http_client
        .get(request_url)
        .send()
        .map_err(|err| format!("HTTP request failed: {err}"))?;
    if !response.status().is_success() {
        return Err(format!("HTTP error status: {}", response.status()));
    }

    // Parse response payload as generic serde_json::Value.
    response
        .json::<Value>()
        .map_err(|err| format!("JSON parse failed: {err}"))
}

/// Fetches current weather, 7-day forecast, and sunrise/sunset times from Open-Meteo.
fn fetch_open_meteo_forecast(
    http_client: &Client,
    latitude: f64,
    longitude: f64,
) -> Result<Value, String> {
    // Build Open-Meteo forecast URL with Asia/Taipei timezone.
    let forecast_url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={latitude}&longitude={longitude}\
        &current=temperature_2m,relative_humidity_2m,apparent_temperature,weather_code,wind_speed_10m,wind_direction_10m\
        &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,wind_speed_10m_max,wind_direction_10m_dominant,sunrise,sunset\
        &timezone=Asia%2FTaipei&forecast_days=7"
    );
    fetch_json(http_client, &forecast_url)
}

/// Overlays real-time CWA automatic weather station observations (O-A0001-001) onto base data.
fn apply_cwa_observation(
    http_client: &Client,
    cwa_api_key: &str,
    cities_map: &mut Map<String, Value>,
) -> Result<(), String> {
    // Request CWA automatic weather station dataset.
    let observation_url = format!(
        "https://opendata.cwa.gov.tw/api/v1/rest/datastore/O-A0001-001?Authorization={cwa_api_key}"
    );
    let response_json = fetch_json(http_client, &observation_url)?;
    let station_list = get_field_case_insensitive(&response_json, &["records"])
        .and_then(|records| get_field_case_insensitive(records, &["Station", "station"]))
        .and_then(Value::as_array)
        .ok_or_else(|| "Missing Station array in O-A0001-001 response".to_string())?;

    // Match the highest-priority station for each configured district.
    for district in TARGET_DISTRICTS {
        let Some(city_object) = cities_map
            .get_mut(district.key)
            .and_then(Value::as_object_mut)
        else {
            continue;
        };

        // Search station names in keyword priority order.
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

        // Overlay temperature, humidity, wind direction, and wind speed (converted m/s -> km/h).
        if let Some(air_temp) = parse_valid_f64(get_field_case_insensitive(
            weather_element,
            &["AirTemperature", "airTemperature"],
        )) {
            current_object.insert("temperature_2m".to_string(), json!(air_temp));
        }
        if let Some(relative_humidity) = parse_valid_f64(get_field_case_insensitive(
            weather_element,
            &["RelativeHumidity", "relativeHumidity"],
        )) {
            current_object.insert("relative_humidity_2m".to_string(), json!(relative_humidity));
        }
        if let Some(wind_direction) = parse_valid_f64(get_field_case_insensitive(
            weather_element,
            &["WindDirection", "windDirection"],
        )) {
            current_object.insert("wind_direction_10m".to_string(), json!(wind_direction));
        }
        if let Some(wind_speed_ms) = parse_valid_f64(get_field_case_insensitive(
            weather_element,
            &["WindSpeed", "windSpeed"],
        )) {
            let wind_speed_kmh = (wind_speed_ms * 3.6 * 10.0).round() / 10.0;
            current_object.insert("wind_speed_10m".to_string(), json!(wind_speed_kmh));
        }
        println!("Applied CWA observation for {} ({})", district.key, station_name);
    }
    Ok(())
}

/// Aggregated daily extrema and representative wind values from multi-period CWA forecasts.
#[derive(Default)]
struct DailyForecastAggregation {
    /// Daily maximum temperature (°C).
    max_temp: Option<f64>,
    /// Daily minimum temperature (°C).
    min_temp: Option<f64>,
    /// Daily maximum precipitation probability (%).
    precipitation_prob: Option<f64>,
    /// Representative daily wind direction (degrees).
    wind_direction_deg: Option<f64>,
    /// Daily maximum wind speed (km/h).
    wind_speed_kmh: Option<f64>,
}

/// Overlays official CWA 1-week Taoyuan township forecasts (F-D0047-007) onto base daily data.
fn apply_cwa_weekly_forecast(
    http_client: &Client,
    cwa_api_key: &str,
    cities_map: &mut Map<String, Value>,
) -> Result<(), String> {
    // Request CWA 1-week forecast for Taoyuan City townships.
    let weekly_url = format!(
        "https://opendata.cwa.gov.tw/api/v1/rest/datastore/F-D0047-007?Authorization={cwa_api_key}"
    );
    let response_json = fetch_json(http_client, &weekly_url)?;
    let first_location_group = get_field_case_insensitive(&response_json, &["records"])
        .and_then(|records| get_field_case_insensitive(records, &["Locations", "locations"]))
        .and_then(Value::as_array)
        .and_then(|groups| groups.first())
        .ok_or_else(|| "Missing Locations array in F-D0047-007 response".to_string())?;

    let township_list =
        get_field_case_insensitive(first_location_group, &["Location", "location"])
            .and_then(Value::as_array)
            .ok_or_else(|| "Missing Location array in F-D0047-007 response".to_string())?;

    // Match each district by name and aggregate 12-hour/3-hour periods into daily slots.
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

        // Copy date strings upfront to avoid mutable/immutable borrow conflicts on daily_object.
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

        // Initialize per-date aggregation map keyed by YYYY-MM-DD.
        let mut daily_aggregations: HashMap<&str, DailyForecastAggregation> = forecast_dates
            .iter()
            .map(|date_str| (date_str.as_str(), DailyForecastAggregation::default()))
            .collect();

        // Walk each weather element and time slot to aggregate daily min/max/pop/wind.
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

                // Update daily aggregation based on the CWA element name.
                if element_name.contains("最高溫度") {
                    if let Some(temp_max) = parse_valid_f64(get_field_case_insensitive(
                        value_obj,
                        &["MaxTemperature", "value"],
                    )) {
                        aggregation.max_temp =
                            Some(aggregation.max_temp.map_or(temp_max, |prev| prev.max(temp_max)));
                    }
                } else if element_name.contains("最低溫度") {
                    if let Some(temp_min) = parse_valid_f64(get_field_case_insensitive(
                        value_obj,
                        &["MinTemperature", "value"],
                    )) {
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
                    if let Some(wind_ms) = parse_valid_f64(get_field_case_insensitive(
                        value_obj,
                        &["WindSpeed", "value"],
                    )) {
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

        // Write aggregated CWA values back into the matching daily array indices.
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
            "Applied CWA weekly forecast for {} ({})",
            district.key, district.name
        );
    }
    Ok(())
}

/// Runs the weather fetch, JSON output, and Kobo dashboard PNG rendering pipeline.
fn run() -> Result<(), String> {
    // Build shared HTTP client with request timeout.
    let http_client = Client::builder()
        .user_agent("KoboWeatherDashboard/1.0")
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|err| format!("Failed to build HTTP client: {err}"))?;

    // Ensure output directories for JSON and PNG assets exist.
    let data_dir = Path::new("docs/data");
    let assets_dir = Path::new("docs/assets");
    fs::create_dir_all(data_dir).map_err(|err| format!("Failed to create docs/data: {err}"))?;
    fs::create_dir_all(assets_dir)
        .map_err(|err| format!("Failed to create docs/assets: {err}"))?;

    // Format current timestamp in Asia/Taipei (UTC+8).
    let taipei_offset = FixedOffset::east_opt(8 * 3600)
        .ok_or_else(|| "Failed to create UTC+8 offset".to_string())?;
    let updated_timestamp = Utc::now()
        .with_timezone(&taipei_offset)
        .format("%Y-%m-%d %H:%M")
        .to_string();

    // Fetch base 7-day forecast and sunrise/sunset from Open-Meteo.
    let mut cities_map = Map::new();
    for district in TARGET_DISTRICTS {
        match fetch_open_meteo_forecast(&http_client, district.latitude, district.longitude) {
            Ok(forecast_value) => {
                cities_map.insert(district.key.to_string(), forecast_value);
                println!("Fetched Open-Meteo base data for {}", district.key);
            }
            Err(err) => eprintln!("Failed Open-Meteo for {}: {}", district.key, err),
        }
    }

    // Overlay official CWA observations and weekly forecasts when CWA_API_KEY is configured.
    let cwa_api_key = env::var("CWA_API_KEY").unwrap_or_default();
    let trimmed_cwa_key = cwa_api_key.trim();
    if !trimmed_cwa_key.is_empty() {
        if let Err(err) = apply_cwa_observation(&http_client, trimmed_cwa_key, &mut cities_map) {
            eprintln!("CWA observation update failed (using base data): {err}");
        }
        if let Err(err) = apply_cwa_weekly_forecast(&http_client, trimmed_cwa_key, &mut cities_map)
        {
            eprintln!("CWA weekly forecast update failed (using base data): {err}");
        }
    } else {
        println!("CWA_API_KEY not set; using Open-Meteo data.");
    }

    // Serialize combined weather data to docs/data/weather.json.
    let output_payload = json!({
        "updated_at": updated_timestamp,
        "cities": Value::Object(cities_map),
    });
    let weather_json_path = data_dir.join("weather.json");
    let serialized_json = serde_json::to_string_pretty(&output_payload)
        .map_err(|err| format!("Failed to serialize weather.json: {err}"))?;
    fs::write(&weather_json_path, serialized_json)
        .map_err(|err| format!("Failed to write weather.json: {err}"))?;

    // Render 1072x1448 Kobo dashboard PNG for each target district.
    for district in TARGET_DISTRICTS {
        if let Some(city_value) = output_payload["cities"].get(district.key) {
            let output_image_path = assets_dir.join(format!("kobo-{}.png", district.key));
            match render::render_kobo_dashboard(
                district.name,
                &updated_timestamp,
                city_value,
                &output_image_path,
            ) {
                Ok(()) => println!("Rendered Kobo dashboard: {}", output_image_path.display()),
                Err(err) => eprintln!("Failed to render Kobo dashboard ({}): {err}", district.key),
            }
        }
    }

    Ok(())
}

/// Entry point: delegates to `run()` and exits non-zero on fatal error.
fn main() {
    // Avoid panics/unwraps in production; report errors to stderr and exit cleanly.
    if let Err(err) = run() {
        eprintln!("Execution failed: {err}");
        std::process::exit(1);
    }
}
