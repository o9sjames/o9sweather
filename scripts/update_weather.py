import json
import os
import urllib.parse
import urllib.request
from datetime import datetime, timezone, timedelta

DISTRICTS = {
    "guanyin": {"name": "觀音區", "station_keywords": ["觀音", "新屋"], "lat": 25.0365, "lon": 121.0822},
    "dayuan": {"name": "大園區", "station_keywords": ["大園", "桃園農改"], "lat": 25.0644, "lon": 121.2022},
}

MAPS = {
    "radar.png": "https://www.cwa.gov.tw/Data/radar/CV1_TW_1000.png",
    "satellite.jpg": "https://cwaopendata.s3.ap-northeast-1.amazonaws.com/Observation/O-B0032-001.jpg",
    "satellite_ir.jpg": "https://cwaopendata.s3.ap-northeast-1.amazonaws.com/Observation/O-B0032-003.jpg",
}

COMPASS_TO_DEG = {
    "偏北風": 0, "北風": 0,
    "北北東風": 22.5, "東北風": 45, "東北偏北風": 22.5, "東北偏東風": 67.5,
    "偏東風": 90, "東風": 90,
    "東南偏東風": 112.5, "東南風": 135, "東南偏南風": 157.5,
    "偏南風": 180, "南風": 180,
    "西南偏南風": 202.5, "西南風": 225, "西南偏西風": 247.5,
    "偏西風": 270, "西風": 270,
    "西北偏西風": 292.5, "西北風": 315, "西北偏北風": 337.5,
}


def fetch_json(url: str) -> dict:
    req = urllib.request.Request(url, headers={"User-Agent": "KoboWeatherDashboard/1.0"})
    with urllib.request.urlopen(req, timeout=25) as resp:
        return json.loads(resp.read().decode("utf-8"))


def download_file(url: str, dest_path: str) -> None:
    req = urllib.request.Request(url, headers={"User-Agent": "KoboWeatherDashboard/1.0"})
    with urllib.request.urlopen(req, timeout=30) as resp:
        data = resp.read()
    with open(dest_path, "wb") as f:
        f.write(data)


def fetch_open_meteo(lat: float, lon: float) -> dict:
    url = (
        f"https://api.open-meteo.com/v1/forecast"
        f"?latitude={lat}&longitude={lon}"
        f"&current=temperature_2m,relative_humidity_2m,apparent_temperature,weather_code,wind_speed_10m,wind_direction_10m"
        f"&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,wind_speed_10m_max,wind_direction_10m_dominant"
        f"&timezone=Asia%2FTaipei&forecast_days=7"
    )
    return fetch_json(url)


def get_ci(d: dict, *keys):
    """Case-insensitive dict lookup."""
    for k in keys:
        if k in d:
            return d[k]
        kl = k.lower()
        for actual_k, v in d.items():
            if actual_k.lower() == kl:
                return v
    return None


def safe_float(val, default=None):
    try:
        f = float(val)
        if f < -90:  # CWA uses -99 for missing observation
            return default
        return f
    except (TypeError, ValueError):
        return default


def apply_cwa_observation(cwa_key: str, result_cities: dict) -> None:
    """Overlay real-time CWA automatic weather station observations (O-A0001-001)."""
    url = f"https://opendata.cwa.gov.tw/api/v1/rest/datastore/O-A0001-001?Authorization={urllib.parse.quote(cwa_key)}"
    data = fetch_json(url)
    records = get_ci(data, "records") or {}
    stations = get_ci(records, "Station", "station") or []

    for city_key, info in DISTRICTS.items():
        if city_key not in result_cities:
            continue
        matched = None
        for kw in info["station_keywords"]:
            for st in stations:
                st_name = get_ci(st, "StationName", "stationName") or ""
                if kw in st_name:
                    matched = st
                    break
            if matched:
                break

        if not matched:
            continue

        obs = get_ci(matched, "WeatherElement", "weatherElement") or {}
        temp = safe_float(get_ci(obs, "AirTemperature", "airTemperature"))
        hum = safe_float(get_ci(obs, "RelativeHumidity", "relativeHumidity"))
        wdir = safe_float(get_ci(obs, "WindDirection", "windDirection"))
        wspd_ms = safe_float(get_ci(obs, "WindSpeed", "windSpeed"))

        cur = result_cities[city_key].setdefault("current", {})
        if temp is not None:
            cur["temperature_2m"] = temp
        if hum is not None:
            cur["relative_humidity_2m"] = hum
        if wdir is not None:
            cur["wind_direction_10m"] = wdir
        if wspd_ms is not None:
            cur["wind_speed_10m"] = round(wspd_ms * 3.6, 1)  # m/s -> km/h
        print(f"Applied CWA observation for {city_key} ({get_ci(matched, 'StationName', 'stationName')})")


def apply_cwa_weekly(cwa_key: str, result_cities: dict) -> None:
    """Overlay official CWA 1-week Taoyuan township forecast (F-D0047-007)."""
    url = f"https://opendata.cwa.gov.tw/api/v1/rest/datastore/F-D0047-007?Authorization={urllib.parse.quote(cwa_key)}"
    data = fetch_json(url)
    records = get_ci(data, "records") or {}
    locations_wrapper = get_ci(records, "Locations", "locations") or []
    if not locations_wrapper:
        return
    townships = get_ci(locations_wrapper[0], "Location", "location") or []

    for city_key, info in DISTRICTS.items():
        if city_key not in result_cities:
            continue
        target_name = info["name"]
        town = None
        for t in townships:
            if get_ci(t, "LocationName", "locationName") == target_name:
                town = t
                break
        if not town:
            continue

        elements = get_ci(town, "WeatherElement", "weatherElement") or []
        daily = result_cities[city_key].get("daily", {})
        dates = daily.get("time", [])
        if not dates:
            continue

        # Map date -> aggregated CWA values
        by_date = {d: {} for d in dates}
        for el in elements:
            el_name = get_ci(el, "ElementName", "elementName") or ""
            times = get_ci(el, "Time", "time") or []
            for t_entry in times:
                start_str = get_ci(t_entry, "StartTime", "startTime", "DataTime", "dataTime") or ""
                date_part = start_str[:10]
                if date_part not in by_date:
                    continue
                vals = get_ci(t_entry, "ElementValue", "elementValue") or []
                if not vals:
                    continue
                v_obj = vals[0] if isinstance(vals, list) else vals

                if "最高溫度" in el_name:
                    v = safe_float(get_ci(v_obj, "MaxTemperature", "value"))
                    if v is not None:
                        by_date[date_part]["max_t"] = max(by_date[date_part].get("max_t", v), v)
                elif "最低溫度" in el_name:
                    v = safe_float(get_ci(v_obj, "MinTemperature", "value"))
                    if v is not None:
                        by_date[date_part]["min_t"] = min(by_date[date_part].get("min_t", v), v)
                elif "降雨機率" in el_name:
                    v = safe_float(get_ci(v_obj, "ProbabilityOfPrecipitation", "value"))
                    if v is not None:
                        by_date[date_part]["pop"] = max(by_date[date_part].get("pop", 0), v)
                elif el_name == "風向":
                    w_txt = get_ci(v_obj, "WindDirection", "value") or ""
                    if w_txt in COMPASS_TO_DEG:
                        by_date[date_part]["wdir"] = COMPASS_TO_DEG[w_txt]
                elif el_name == "風速":
                    w_ms = safe_float(get_ci(v_obj, "WindSpeed", "value"))
                    if w_ms is not None:
                        by_date[date_part]["wspd"] = max(by_date[date_part].get("wspd", 0), round(w_ms * 3.6, 1))

        for idx, d in enumerate(dates):
            agg = by_date[d]
            if "max_t" in agg:
                daily["temperature_2m_max"][idx] = agg["max_t"]
            if "min_t" in agg:
                daily["temperature_2m_min"][idx] = agg["min_t"]
            if "pop" in agg:
                daily["precipitation_probability_max"][idx] = agg["pop"]
            if "wdir" in agg:
                daily["wind_direction_10m_dominant"][idx] = agg["wdir"]
            if "wspd" in agg:
                daily["wind_speed_10m_max"][idx] = agg["wspd"]

        print(f"Applied CWA weekly forecast for {city_key} ({target_name})")


def main() -> None:
    base_dir = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    data_dir = os.path.join(base_dir, "docs", "data")
    assets_dir = os.path.join(base_dir, "docs", "assets")
    os.makedirs(data_dir, exist_ok=True)
    os.makedirs(assets_dir, exist_ok=True)

    tz_taipei = timezone(timedelta(hours=8))
    now_str = datetime.now(tz_taipei).strftime("%Y-%m-%d %H:%M")

    result = {
        "updated_at": now_str,
        "cities": {},
    }

    # 1. Base 7-day + current weather from Open-Meteo (reliable fallback)
    for key, info in DISTRICTS.items():
        try:
            result["cities"][key] = fetch_open_meteo(info["lat"], info["lon"])
            print(f"Fetched Open-Meteo base data for {key}")
        except Exception as e:
            print(f"Failed Open-Meteo for {key}: {e}")

    # 2. Overlay official CWA observations & 1-week forecast if CWA_API_KEY is set
    cwa_key = os.environ.get("CWA_API_KEY", "").strip()
    if cwa_key:
        try:
            apply_cwa_observation(cwa_key, result["cities"])
        except Exception as e:
            print(f"CWA observation fetch failed (using base data): {e}")
        try:
            apply_cwa_weekly(cwa_key, result["cities"])
        except Exception as e:
            print(f"CWA weekly forecast fetch failed (using base data): {e}")
    else:
        print("CWA_API_KEY not set; using Open-Meteo data.")

    weather_path = os.path.join(data_dir, "weather.json")
    with open(weather_path, "w", encoding="utf-8") as f:
        json.dump(result, f, ensure_ascii=False, indent=2)

    # 3. Download CWA radar and satellite cloud maps
    for filename, url in MAPS.items():
        dest = os.path.join(assets_dir, filename)
        try:
            download_file(url, dest)
            print(f"Downloaded {filename}")
        except Exception as e:
            print(f"Failed to download {filename}: {e}")


if __name__ == "__main__":
    main()
