//! Kobo Clara Colour 專用 1072x1448 彩色電子紙天氣看板繪圖模組。
//! 使用純 Rust 的 `image`、`imageproc` 與 `ab_glyph` 直接渲染高對比字體、
//! Garmin 風格日出／日沒弧線插圖、旋轉風向箭頭與未來七天溫度長條圖。

use ab_glyph::{FontVec, PxScale};
use chrono::{Datelike, NaiveDate, Weekday};
use image::{Rgb, RgbImage};
use imageproc::drawing::{
    draw_filled_circle_mut, draw_filled_rect_mut, draw_hollow_rect_mut, draw_line_segment_mut,
    draw_polygon_mut, draw_text_mut, text_size,
};
use imageproc::point::Point;
use imageproc::rect::Rect;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

/// Kobo Clara Colour 原生直向螢幕寬度（像素）。
const CANVAS_WIDTH: u32 = 1072;
/// Kobo Clara Colour 原生直向螢幕高度（像素）。
const CANVAS_HEIGHT: u32 = 1448;

/// 電子紙純白背景色。
const COLOR_WHITE: Rgb<u8> = Rgb([255, 255, 255]);
/// 電子紙純黑主文字與邊框色。
const COLOR_BLACK: Rgb<u8> = Rgb([0, 0, 0]);
/// 次要說明文字使用的深灰高對比色。
const COLOR_DARK_GRAY: Rgb<u8> = Rgb([45, 55, 72]);
/// 分隔線與溫度條底槽使用的淺灰色。
const COLOR_LIGHT_GRAY: Rgb<u8> = Rgb([210, 210, 210]);
/// 降雨機率、風向與低溫使用的深藍色。
const COLOR_BLUE: Rgb<u8> = Rgb([0, 68, 204]);
/// 高溫與日沒時間使用的深紅色。
const COLOR_RED: Rgb<u8> = Rgb([204, 34, 0]);
/// 晴朗與日出時間使用的橘色。
const COLOR_ORANGE: Rgb<u8> = Rgb([234, 88, 12]);
/// 每日預報風向箭頭使用的深綠色。
const COLOR_GREEN: Rgb<u8> = Rgb([22, 128, 61]);

/// 遞迴搜尋系統字型目錄，優先回傳 NotoSansCJK 粗體字型路徑以提升電子紙辨識度。
fn find_cjk_font_recursive(search_dir: &Path) -> Option<PathBuf> {
    let dir_entries = fs::read_dir(search_dir).ok()?;
    let mut regular_fallback: Option<PathBuf> = None;

    // 走訪子目錄與字型檔，優先挑選 Bold 字重，找不到則保留 Regular 備援。
    for entry in dir_entries.flatten() {
        let entry_path = entry.path();
        if entry_path.is_dir() {
            if let Some(found_in_subdir) = find_cjk_font_recursive(&entry_path) {
                return Some(found_in_subdir);
            }
        } else if let Some(file_name) = entry_path.file_name().and_then(|name| name.to_str()) {
            let lowercase_name = file_name.to_lowercase();
            let is_font_file = lowercase_name.ends_with(".ttc")
                || lowercase_name.ends_with(".ttf")
                || lowercase_name.ends_with(".otf");
            let is_cjk_font =
                lowercase_name.contains("notosanscjk") || lowercase_name.contains("zenhei");

            if is_font_file && is_cjk_font {
                if lowercase_name.contains("bold") {
                    return Some(entry_path);
                }
                regular_fallback = Some(entry_path);
            }
        }
    }
    regular_fallback
}

/// 從常見系統路徑載入繁體中文無襯線粗體字型（Ubuntu CI 與 Windows 皆可適用）。
fn load_cjk_font() -> Result<FontVec, String> {
    // 依序檢查 Linux GitHub Runner 與 Windows 本機的常見中文字型路徑。
    let candidate_font_paths = [
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Bold.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "C:\\Windows\\Fonts\\msjhbd.ttc",
        "C:\\Windows\\Fonts\\msjh.ttc",
    ];

    for font_path_str in candidate_font_paths {
        let font_path = Path::new(font_path_str);
        if font_path.exists() {
            let font_bytes =
                fs::read(font_path).map_err(|err| format!("讀取字型檔失敗: {err}"))?;
            return FontVec::try_from_vec(font_bytes)
                .map_err(|err| format!("解析字型檔失敗: {err}"));
        }
    }

    // 若預設路徑皆不存在，遞迴搜尋 /usr/share/fonts 作為備援。
    if let Some(discovered_path) = find_cjk_font_recursive(Path::new("/usr/share/fonts")) {
        let font_bytes =
            fs::read(&discovered_path).map_err(|err| format!("讀取字型檔失敗: {err}"))?;
        return FontVec::try_from_vec(font_bytes).map_err(|err| format!("解析字型檔失敗: {err}"));
    }

    Err("找不到可用的系統 CJK 中文字型".to_string())
}

/// 將 WMO 天氣代碼對應為簡短雙字中文天氣狀態與高對比電子紙代表色。
fn weather_code_to_short(weather_code: i64) -> (&'static str, Rgb<u8>) {
    // 維持兩個中文字寬度，確保在 200% 放大字體下表格依然整齊對齊。
    match weather_code {
        0 => ("晴朗", COLOR_ORANGE),
        1 | 2 => ("多雲", COLOR_DARK_GRAY),
        3 => ("陰天", COLOR_DARK_GRAY),
        45 | 48 => ("有霧", COLOR_DARK_GRAY),
        51..=57 => ("小雨", COLOR_BLUE),
        61..=67 => ("有雨", COLOR_BLUE),
        80..=82 => ("陣雨", COLOR_BLUE),
        95..=99 => ("雷雨", COLOR_RED),
        _ => ("多雲", COLOR_DARK_GRAY),
    }
}

/// 將氣象學風向角度（0°～360°）轉換為簡短的八方位中文名稱。
fn degrees_to_short_compass(direction_deg: f64) -> &'static str {
    // 以 45 度為區間四捨五入對應八個主要方位。
    let compass_labels = ["北", "東北", "東", "東南", "南", "西南", "西", "西北"];
    let normalized_deg = ((direction_deg % 360.0) + 360.0) % 360.0;
    let sector_index = (normalized_deg / 45.0).round() as usize % 8;
    compass_labels[sector_index]
}

/// 在指定中心座標繪製依風向旋轉的實心風向箭頭。
fn draw_wind_arrow(
    canvas: &mut RgbImage,
    center_x: i32,
    center_y: i32,
    direction_deg: f64,
    arrow_radius: f64,
    arrow_color: Rgb<u8>,
) {
    // 氣象學風向代表風「吹來的方向」，因此箭頭需加轉 180° 指向風「吹往的方向」。
    let rotation_rad = (direction_deg + 180.0).to_radians();
    let rotate_point = |offset_x: f64, offset_y: f64| -> Point<i32> {
        let rotated_x = offset_x * rotation_rad.cos() - offset_y * rotation_rad.sin();
        let rotated_y = offset_x * rotation_rad.sin() + offset_y * rotation_rad.cos();
        Point::new(
            (center_x as f64 + rotated_x).round() as i32,
            (center_y as f64 + rotated_y).round() as i32,
        )
    };

    // 定義箭頭尖端、左右翼與尾端內凹四個頂點並填滿繪製。
    let arrow_polygon = [
        rotate_point(0.0, -arrow_radius),
        rotate_point(arrow_radius * 0.65, arrow_radius * 0.8),
        rotate_point(0.0, arrow_radius * 0.35),
        rotate_point(-arrow_radius * 0.65, arrow_radius * 0.8),
    ];
    draw_polygon_mut(canvas, &arrow_polygon, arrow_color);
}

/// 以指定水平中心座標置中繪製文字。
fn draw_centered_text(
    canvas: &mut RgbImage,
    color: Rgb<u8>,
    center_x: i32,
    top_y: i32,
    scale: PxScale,
    font: &FontVec,
    text: &str,
) {
    // 透過 text_size 計算實際像素寬度，確保文字精確置中。
    let (text_width, _) = text_size(scale, font, text);
    let left_x = center_x - (text_width as i32) / 2;
    draw_text_mut(canvas, color, left_x, top_y, scale, font, text);
}

/// 繪製仿 Garmin Instinct 手錶風格的日出／日沒弧形地平線、太陽雲朵與時間膠囊條。
fn draw_garmin_sun_widget(
    canvas: &mut RgbImage,
    center_x: i32,
    arc_top_y: i32,
    font: &FontVec,
    sunrise_text: &str,
    sunset_text: &str,
) {
    // 1. 繪製寬且平緩的拋物線弧形地平線，重複偏移上下像素以加粗線條。
    let arc_half_width = 148i32;
    let mut previous_point: Option<(f32, f32)> = None;
    for delta_x in (-arc_half_width..=arc_half_width).step_by(4) {
        let normalized_x = (delta_x as f32) / (arc_half_width as f32);
        let point_y = (arc_top_y as f32) + 26.0 * normalized_x * normalized_x;
        let point_x = (center_x + delta_x) as f32;
        if let Some((prev_x, prev_y)) = previous_point {
            for stroke_offset in [-2.0_f32, -1.0, 0.0, 1.0, 2.0] {
                draw_line_segment_mut(
                    canvas,
                    (prev_x, prev_y + stroke_offset),
                    (point_x, point_y + stroke_offset),
                    COLOR_BLACK,
                );
            }
        }
        previous_point = Some((point_x, point_y));
    }

    // 2. 繪製從白雲後方升起的太陽與放射狀光芒。
    let sun_center_x = center_x - 32;
    let sun_center_y = arc_top_y - 48;
    let sun_fill_color = Rgb([245, 158, 11]);
    draw_filled_circle_mut(canvas, (sun_center_x, sun_center_y), 24, sun_fill_color);

    let sun_ray_segments = [
        (0.0_f32, -32.0_f32, 0.0_f32, -44.0_f32),
        (-24.0, -24.0, -34.0, -34.0),
        (24.0, -24.0, 34.0, -34.0),
        (-32.0, 0.0, -44.0, 0.0),
    ];
    for (start_x, start_y, end_x, end_y) in sun_ray_segments {
        for stroke_offset in [-1.5_f32, 0.0, 1.5] {
            draw_line_segment_mut(
                canvas,
                (sun_center_x as f32 + start_x + stroke_offset, sun_center_y as f32 + start_y),
                (sun_center_x as f32 + end_x + stroke_offset, sun_center_y as f32 + end_y),
                COLOR_ORANGE,
            );
        }
    }

    // 3. 以先畫黑底外擴、再填白底內縮的方式繪製前景白雲輪廓。
    let cloud_base_y = arc_top_y - 24;
    let cloud_puffs = [
        (center_x - 18, cloud_base_y - 4, 24),
        (center_x + 12, cloud_base_y - 10, 30),
        (center_x + 42, cloud_base_y + 4, 20),
    ];
    for &(puff_x, puff_y, puff_radius) in &cloud_puffs {
        draw_filled_circle_mut(canvas, (puff_x, puff_y), puff_radius + 4, COLOR_BLACK);
    }
    draw_filled_rect_mut(
        canvas,
        Rect::at(center_x - 42, cloud_base_y - 4).of_size(104, 30),
        COLOR_BLACK,
    );
    for &(puff_x, puff_y, puff_radius) in &cloud_puffs {
        draw_filled_circle_mut(canvas, (puff_x, puff_y), puff_radius, COLOR_WHITE);
    }
    draw_filled_rect_mut(
        canvas,
        Rect::at(center_x - 38, cloud_base_y).of_size(96, 24),
        COLOR_WHITE,
    );

    // 4. 在弧線下方繪製置中分隔的日出／日沒黑框膠囊條。
    let pill_width = 336u32;
    let pill_height = 80u32;
    let pill_x = center_x - (pill_width as i32) / 2;
    let pill_y = arc_top_y + 44;

    draw_filled_rect_mut(
        canvas,
        Rect::at(pill_x, pill_y).of_size(pill_width, pill_height),
        COLOR_BLACK,
    );
    draw_filled_rect_mut(
        canvas,
        Rect::at(pill_x + 4, pill_y + 4).of_size(pill_width - 8, pill_height - 8),
        COLOR_WHITE,
    );
    draw_filled_rect_mut(
        canvas,
        Rect::at(center_x - 2, pill_y + 10).of_size(4, pill_height - 20),
        COLOR_BLACK,
    );

    // 計算膠囊左右兩半部的中心 X 座標，讓日出／日沒時間與中文標籤精確置中。
    let left_half_center_x = pill_x + (pill_width as i32) / 4;
    let right_half_center_x = center_x + (pill_width as i32) / 4;

    draw_centered_text(
        canvas,
        COLOR_ORANGE,
        left_half_center_x,
        pill_y + 14,
        PxScale::from(50.0),
        font,
        sunrise_text,
    );
    draw_centered_text(
        canvas,
        COLOR_RED,
        right_half_center_x,
        pill_y + 14,
        PxScale::from(50.0),
        font,
        sunset_text,
    );
    draw_centered_text(
        canvas,
        COLOR_DARK_GRAY,
        left_half_center_x,
        pill_y + 88,
        PxScale::from(34.0),
        font,
        "日出",
    );
    draw_centered_text(
        canvas,
        COLOR_DARK_GRAY,
        right_half_center_x,
        pill_y + 88,
        PxScale::from(34.0),
        font,
        "日沒",
    );
}

/// 繪製 3 像素寬的電子紙高對比外框矩形。
fn draw_border_box(canvas: &mut RgbImage, box_x: i32, box_y: i32, box_width: u32, box_height: u32) {
    // 連續向內繪製三層空心矩形以形成粗黑邊框。
    for border_inset in 0..3 {
        draw_hollow_rect_mut(
            canvas,
            Rect::at(box_x + border_inset, box_y + border_inset).of_size(
                box_width - (border_inset as u32) * 2,
                box_height - (border_inset as u32) * 2,
            ),
            COLOR_BLACK,
        );
    }
}

/// 將 YYYY-MM-DD 日期字串轉換為「星期幾／今天」與「MM/DD」兩段顯示文字。
fn format_day_parts(date_str: &str, day_index: usize) -> (String, String) {
    let month_day = date_str.get(5..).unwrap_or(date_str).replace('-', "/");

    // 首日顯示「今天」，其餘日期直接透過 Weekday 列舉取得中文星期（無額外字串配置）。
    if day_index == 0 {
        return ("今天".to_string(), month_day);
    }
    if let Ok(parsed_date) = NaiveDate::parse_from_str(date_str, "%Y-%m-%d") {
        let weekday_label = match parsed_date.weekday() {
            Weekday::Mon => "週一",
            Weekday::Tue => "週二",
            Weekday::Wed => "週三",
            Weekday::Thu => "週四",
            Weekday::Fri => "週五",
            Weekday::Sat => "週六",
            Weekday::Sun => "週日",
        };
        return (weekday_label.to_string(), month_day);
    }
    (date_str.to_string(), String::new())
}

/// 渲染指定行政區的 1072x1448 Kobo 專用天氣看板並儲存為 PNG 檔案。
pub fn render_kobo_dashboard(
    district_name: &str,
    updated_at: &str,
    city_data: &Value,
    output_path: &Path,
) -> Result<(), String> {
    // 載入粗體中文字型並初始化純白底畫布。
    let font = load_cjk_font()?;
    let mut canvas = RgbImage::from_pixel(CANVAS_WIDTH, CANVAS_HEIGHT, COLOR_WHITE);

    let outer_margin = 16i32;
    let inner_width = CANVAS_WIDTH - (outer_margin as u32) * 2;

    // 1. 繪製頂部資訊卡（桃園大園名稱放大 200%、更新時間、即時溫度與風場）。
    draw_border_box(&mut canvas, outer_margin, 16, inner_width, 416);
    let title_text = format!("桃園 {district_name}");
    let title_scale = PxScale::from(128.0);
    draw_text_mut(
        &mut canvas,
        COLOR_BLACK,
        outer_margin + 18,
        22,
        title_scale,
        &font,
        &title_text,
    );
    let short_updated_at = updated_at.get(5..).unwrap_or(updated_at);
    draw_text_mut(
        &mut canvas,
        COLOR_DARK_GRAY,
        outer_margin + 22,
        154,
        PxScale::from(32.0),
        &font,
        &format!("更新 {short_updated_at}"),
    );

    // 解析即時天氣觀測與今日日出／日沒時間。
    let current_weather = &city_data["current"];
    let current_temp = current_weather["temperature_2m"]
        .as_f64()
        .unwrap_or(0.0)
        .round() as i32;
    let apparent_temp = current_weather["apparent_temperature"]
        .as_f64()
        .unwrap_or(0.0)
        .round() as i32;
    let humidity_percent = current_weather["relative_humidity_2m"]
        .as_f64()
        .unwrap_or(0.0)
        .round() as i32;
    let wind_direction_deg = current_weather["wind_direction_10m"].as_f64().unwrap_or(0.0);
    let wind_speed_kmh = current_weather["wind_speed_10m"]
        .as_f64()
        .unwrap_or(0.0)
        .round() as i32;
    let current_weather_code = current_weather["weather_code"].as_i64().unwrap_or(2);
    let (current_cond_text, current_cond_color) = weather_code_to_short(current_weather_code);

    let sunrise_time = city_data["daily"]["sunrise"]
        .get(0)
        .and_then(Value::as_str)
        .and_then(|iso_str| iso_str.get(11..16))
        .unwrap_or("--:--");
    let sunset_time = city_data["daily"]["sunset"]
        .get(0)
        .and_then(Value::as_str)
        .and_then(|iso_str| iso_str.get(11..16))
        .unwrap_or("--:--");

    // 繪製左側超大即時溫度、體感濕度與風向風速。
    draw_text_mut(
        &mut canvas,
        COLOR_BLACK,
        outer_margin + 16,
        192,
        PxScale::from(148.0),
        &font,
        &format!("{current_temp}°"),
    );
    draw_text_mut(
        &mut canvas,
        current_cond_color,
        outer_margin + 276,
        204,
        PxScale::from(54.0),
        &font,
        current_cond_text,
    );
    draw_text_mut(
        &mut canvas,
        COLOR_BLACK,
        outer_margin + 276,
        270,
        PxScale::from(36.0),
        &font,
        &format!("體感{apparent_temp}° 濕度{humidity_percent}%"),
    );
    draw_wind_arrow(
        &mut canvas,
        outer_margin + 44,
        378,
        wind_direction_deg,
        22.0,
        COLOR_BLUE,
    );
    draw_text_mut(
        &mut canvas,
        COLOR_BLUE,
        outer_margin + 80,
        354,
        PxScale::from(46.0),
        &font,
        &format!(
            "{}風 {} km/h",
            degrees_to_short_compass(wind_direction_deg),
            wind_speed_kmh
        ),
    );

    // 繪製右側垂直分隔線與 Garmin 風格日出／日沒元件。
    draw_filled_rect_mut(
        &mut canvas,
        Rect::at(676, 36).of_size(3, 376),
        COLOR_LIGHT_GRAY,
    );
    draw_garmin_sun_widget(&mut canvas, 864, 174, &font, sunrise_time, sunset_time);

    // 2. 繪製未來七天預報卡片外框與標題列。
    let forecast_card_y = 448i32;
    let forecast_card_height = 984u32;
    draw_border_box(
        &mut canvas,
        outer_margin,
        forecast_card_y,
        inner_width,
        forecast_card_height,
    );
    draw_text_mut(
        &mut canvas,
        COLOR_BLACK,
        outer_margin + 20,
        forecast_card_y + 14,
        PxScale::from(48.0),
        &font,
        "未來七天預報",
    );
    draw_text_mut(
        &mut canvas,
        COLOR_DARK_GRAY,
        696,
        forecast_card_y + 26,
        PxScale::from(32.0),
        &font,
        "降雨 / 氣溫 / 風向",
    );
    draw_filled_rect_mut(
        &mut canvas,
        Rect::at(outer_margin + 16, forecast_card_y + 74).of_size(inner_width - 32, 3),
        COLOR_BLACK,
    );

    // 直接借用 daily JSON 陣列切片，避免多餘的 Vec 配置與複製。
    let daily_data = &city_data["daily"];
    let empty_slice: &[Value] = &[];
    let date_list = daily_data["time"].as_array().map(Vec::as_slice).unwrap_or(empty_slice);
    let max_temp_list = daily_data["temperature_2m_max"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(empty_slice);
    let min_temp_list = daily_data["temperature_2m_min"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(empty_slice);
    let pop_list = daily_data["precipitation_probability_max"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(empty_slice);
    let code_list = daily_data["weather_code"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(empty_slice);
    let wind_dir_list = daily_data["wind_direction_10m_dominant"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(empty_slice);
    let wind_speed_list = daily_data["wind_speed_10m_max"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(empty_slice);

    // 計算七天內的全域最低與最高溫，作為溫差長條圖的統一比例尺。
    let mut global_min_temp = 999.0_f64;
    let mut global_max_temp = -999.0_f64;
    for day_index in 0..date_list.len() {
        if let Some(temp_min) = min_temp_list.get(day_index).and_then(Value::as_f64) {
            global_min_temp = global_min_temp.min(temp_min);
        }
        if let Some(temp_max) = max_temp_list.get(day_index).and_then(Value::as_f64) {
            global_max_temp = global_max_temp.max(temp_max);
        }
    }
    let temp_span = (global_max_temp - global_min_temp).max(1.0);

    // 逐列繪製未來七天預報列（每列高度 126px）。
    let row_start_y = forecast_card_y + 88;
    let row_height = 126i32;

    for (day_index, date_value) in date_list.iter().take(7).enumerate() {
        let row_y = row_start_y + (day_index as i32) * row_height;
        if day_index > 0 {
            draw_filled_rect_mut(
                &mut canvas,
                Rect::at(outer_margin + 18, row_y - 4).of_size(inner_width - 36, 2),
                COLOR_LIGHT_GRAY,
            );
        }

        let date_str = date_value.as_str().unwrap_or("");
        let (day_main_label, day_sub_label) = format_day_parts(date_str, day_index);
        let day_weather_code = code_list.get(day_index).and_then(Value::as_i64).unwrap_or(2);
        let (day_cond_text, day_cond_color) = weather_code_to_short(day_weather_code);
        let day_pop = pop_list
            .get(day_index)
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .round() as i32;
        let day_min_temp = min_temp_list
            .get(day_index)
            .and_then(Value::as_f64)
            .unwrap_or(20.0);
        let day_max_temp = max_temp_list
            .get(day_index)
            .and_then(Value::as_f64)
            .unwrap_or(25.0);
        let day_wind_deg = wind_dir_list
            .get(day_index)
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let day_wind_kmh = wind_speed_list
            .get(day_index)
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .round() as i32;

        // 繪製日期、天氣狀態與降雨機率。
        draw_text_mut(
            &mut canvas,
            COLOR_BLACK,
            outer_margin + 18,
            row_y + 18,
            PxScale::from(50.0),
            &font,
            &day_main_label,
        );
        draw_text_mut(
            &mut canvas,
            COLOR_DARK_GRAY,
            outer_margin + 22,
            row_y + 76,
            PxScale::from(34.0),
            &font,
            &day_sub_label,
        );
        draw_text_mut(
            &mut canvas,
            day_cond_color,
            198,
            row_y + 38,
            PxScale::from(48.0),
            &font,
            day_cond_text,
        );
        draw_text_mut(
            &mut canvas,
            COLOR_BLUE,
            345,
            row_y + 38,
            PxScale::from(48.0),
            &font,
            &format!("{day_pop}%"),
        );

        // 繪製最低溫、比例溫差條與最高溫。
        draw_text_mut(
            &mut canvas,
            COLOR_BLUE,
            468,
            row_y + 38,
            PxScale::from(48.0),
            &font,
            &format!("{}°", day_min_temp.round() as i32),
        );

        let bar_x = 562;
        let bar_width = 100.0_f64;
        draw_filled_rect_mut(
            &mut canvas,
            Rect::at(bar_x, row_y + 52).of_size(bar_width as u32, 24),
            COLOR_LIGHT_GRAY,
        );
        let bar_left_offset = (((day_min_temp - global_min_temp) / temp_span) * bar_width).round() as i32;
        let bar_fill_width =
            ((((day_max_temp - day_min_temp) / temp_span) * bar_width).round() as u32).max(20);
        draw_filled_rect_mut(
            &mut canvas,
            Rect::at(bar_x + bar_left_offset, row_y + 52).of_size(bar_fill_width, 24),
            COLOR_RED,
        );

        draw_text_mut(
            &mut canvas,
            COLOR_RED,
            676,
            row_y + 38,
            PxScale::from(48.0),
            &font,
            &format!("{}°", day_max_temp.round() as i32),
        );

        // 繪製風向旋轉箭頭、方位與最大風速。
        draw_wind_arrow(&mut canvas, 800, row_y + 62, day_wind_deg, 18.0, COLOR_GREEN);
        draw_text_mut(
            &mut canvas,
            COLOR_BLACK,
            828,
            row_y + 40,
            PxScale::from(44.0),
            &font,
            &format!("{} {}", degrees_to_short_compass(day_wind_deg), day_wind_kmh),
        );
    }

    // 將渲染完成的 Kobo 看板圖輸出至指定 PNG 路徑。
    canvas
        .save(output_path)
        .map_err(|err| format!("儲存 Kobo 看板圖 {} 失敗: {err}", output_path.display()))
}
