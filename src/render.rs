use ab_glyph::{FontVec, PxScale};
use chrono::NaiveDate;
use image::{Rgb, RgbImage};
use imageproc::drawing::{
    draw_filled_circle_mut, draw_filled_rect_mut, draw_hollow_circle_mut, draw_hollow_rect_mut,
    draw_line_segment_mut, draw_polygon_mut, draw_text_mut,
};
use imageproc::point::Point;
use imageproc::rect::Rect;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

const WIDTH: u32 = 1072;
const HEIGHT: u32 = 1448;

const WHITE: Rgb<u8> = Rgb([255, 255, 255]);
const BLACK: Rgb<u8> = Rgb([0, 0, 0]);
const DARK_GRAY: Rgb<u8> = Rgb([55, 65, 81]);
const LIGHT_GRAY: Rgb<u8> = Rgb([220, 220, 220]);
const BLUE: Rgb<u8> = Rgb([0, 68, 204]);
const RED: Rgb<u8> = Rgb([204, 34, 0]);
const ORANGE: Rgb<u8> = Rgb([234, 88, 12]);
const GREEN: Rgb<u8> = Rgb([22, 128, 61]);

fn find_cjk_font_recursive(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_cjk_font_recursive(&path) {
                return Some(found);
            }
        } else if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
            let lower = name.to_lowercase();
            if (lower.ends_with(".ttc") || lower.ends_with(".ttf") || lower.ends_with(".otf"))
                && (lower.contains("notosanscjk") || lower.contains("zenhei"))
            {
                return Some(path);
            }
        }
    }
    None
}

fn load_font() -> Result<FontVec, String> {
    let candidates = [
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "C:\\Windows\\Fonts\\msjh.ttc",
        "C:\\Windows\\Fonts\\mingliu.ttc",
    ];
    for p in candidates {
        let path = Path::new(p);
        if path.exists() {
            let data = fs::read(path).map_err(|e| format!("read font error: {e}"))?;
            return FontVec::try_from_vec(data).map_err(|e| format!("parse font error: {e}"));
        }
    }
    if let Some(found) = find_cjk_font_recursive(Path::new("/usr/share/fonts")) {
        let data = fs::read(&found).map_err(|e| format!("read font error: {e}"))?;
        return FontVec::try_from_vec(data).map_err(|e| format!("parse font error: {e}"));
    }
    Err("No CJK font found on system".to_string())
}

fn weather_code_to_text(code: i64) -> (&'static str, Rgb<u8>) {
    match code {
        0 => ("晴朗", ORANGE),
        1 | 2 => ("多雲時晴", DARK_GRAY),
        3 => ("陰天", DARK_GRAY),
        45 | 48 => ("有霧", DARK_GRAY),
        51..=57 => ("毛毛雨", BLUE),
        61..=67 => ("有雨", BLUE),
        80..=82 => ("陣雨", BLUE),
        95..=99 => ("雷雨", RED),
        _ => ("多雲", DARK_GRAY),
    }
}

fn deg_to_compass(deg: f64) -> &'static str {
    let dirs = ["北風", "東北風", "東風", "東南風", "南風", "西南風", "西風", "西北風"];
    let idx = (((deg % 360.0) + 360.0) % 360.0 / 45.0).round() as usize % 8;
    dirs[idx]
}

fn draw_wind_arrow(img: &mut RgbImage, cx: i32, cy: i32, deg: f64, radius: f64, color: Rgb<u8>) {
    // Meteorological wind direction is where wind blows FROM; arrow points where it blows TO (deg + 180)
    let rad = (deg + 180.0).to_radians();
    let rot = |dx: f64, dy: f64| -> Point<i32> {
        let rx = dx * rad.cos() - dy * rad.sin();
        let ry = dx * rad.sin() + dy * rad.cos();
        Point::new((cx as f64 + rx).round() as i32, (cy as f64 + ry).round() as i32)
    };
    let pts = [
        rot(0.0, -radius),
        rot(radius * 0.65, radius * 0.8),
        rot(0.0, radius * 0.35),
        rot(-radius * 0.65, radius * 0.8),
    ];
    draw_polygon_mut(img, &pts, color);
}

fn draw_garmin_sun_widget(
    img: &mut RgbImage,
    cx: i32,
    arc_y: i32,
    font: &FontVec,
    sunrise: &str,
    sunset: &str,
) {
    // 1. Shallow curved horizon arc (like Garmin Instinct watch face)
    let half_w = 124i32;
    let mut prev: Option<(f32, f32)> = None;
    for dx in (-half_w..=half_w).step_by(4) {
        let norm = (dx as f32) / (half_w as f32);
        let y = (arc_y as f32) + 20.0 * norm * norm;
        let x = (cx + dx) as f32;
        if let Some((px, py)) = prev {
            for t in [-1.0_f32, 0.0, 1.0] {
                draw_line_segment_mut(img, (px, py + t), (x, y + t), BLACK);
            }
        }
        prev = Some((x, y));
    }

    // 2. Sun with rays peeking behind a crisp cloud sitting on the arc
    let sun_cx = cx - 22;
    let sun_cy = arc_y - 34;
    let sun_color = Rgb([245, 158, 11]);
    draw_filled_circle_mut(img, (sun_cx, sun_cy), 16, sun_color);
    let rays = [
        (0.0_f32, -22.0_f32, 0.0_f32, -30.0_f32),
        (-16.0, -16.0, -22.0, -22.0),
        (16.0, -16.0, 22.0, -22.0),
        (-22.0, 0.0, -30.0, 0.0),
    ];
    for (x1, y1, x2, y2) in rays {
        for off in [-1.0_f32, 0.0, 1.0] {
            draw_line_segment_mut(
                img,
                (sun_cx as f32 + x1 + off, sun_cy as f32 + y1),
                (sun_cx as f32 + x2 + off, sun_cy as f32 + y2),
                ORANGE,
            );
        }
    }

    // Cloud foreground (white fill + black outline)
    let cl_y = arc_y - 18;
    let puffs = [
        (cx - 12, cl_y - 2, 16),
        (cx + 8, cl_y - 6, 20),
        (cx + 28, cl_y + 2, 14),
    ];
    for &(px, py, r) in &puffs {
        draw_filled_circle_mut(img, (px, py), r + 3, BLACK);
    }
    draw_filled_rect_mut(img, Rect::at(cx - 28, cl_y - 2).of_size(70, 21), BLACK);
    for &(px, py, r) in &puffs {
        draw_filled_circle_mut(img, (px, py), r, WHITE);
    }
    draw_filled_rect_mut(img, Rect::at(cx - 25, cl_y).of_size(64, 16), WHITE);
    draw_hollow_circle_mut(img, (cx - 12, cl_y - 2), 16, BLACK);

    // 3. Garmin-style chamfered/pill bar below arc:  06:28 | 17:09
    let bar_w = 248u32;
    let bar_h = 50u32;
    let bar_x = cx - (bar_w as i32) / 2;
    let bar_y = arc_y + 38;

    draw_filled_rect_mut(img, Rect::at(bar_x, bar_y).of_size(bar_w, bar_h), BLACK);
    draw_filled_rect_mut(
        img,
        Rect::at(bar_x + 3, bar_y + 3).of_size(bar_w - 6, bar_h - 6),
        WHITE,
    );
    // Center vertical divider
    draw_filled_rect_mut(img, Rect::at(cx - 1, bar_y + 6).of_size(3, bar_h - 12), BLACK);

    // Sunrise & Sunset times inside the pill
    draw_text_mut(
        img,
        ORANGE,
        bar_x + 18,
        bar_y + 10,
        PxScale::from(30.0),
        font,
        sunrise,
    );
    draw_text_mut(
        img,
        RED,
        cx + 18,
        bar_y + 10,
        PxScale::from(30.0),
        font,
        sunset,
    );

    // Subtle labels below the pill
    draw_text_mut(
        img,
        DARK_GRAY,
        bar_x + 34,
        bar_y + 56,
        PxScale::from(22.0),
        font,
        "日出",
    );
    draw_text_mut(
        img,
        DARK_GRAY,
        cx + 38,
        bar_y + 56,
        PxScale::from(22.0),
        font,
        "日沒",
    );
}

fn draw_border_box(img: &mut RgbImage, x: i32, y: i32, w: u32, h: u32) {
    draw_hollow_rect_mut(img, Rect::at(x, y).of_size(w, h), BLACK);
    draw_hollow_rect_mut(img, Rect::at(x + 1, y + 1).of_size(w - 2, h - 2), BLACK);
}

fn format_day_label(date_str: &str, idx: usize) -> String {
    if idx == 0 {
        return format!("今天 ({})", &date_str[5..].replace('-', "/"));
    }
    if let Ok(d) = NaiveDate::parse_from_str(date_str, "%Y-%m-%d") {
        let w = match d.format("%u").to_string().as_str() {
            "1" => "週一",
            "2" => "週二",
            "3" => "週三",
            "4" => "週四",
            "5" => "週五",
            "6" => "週六",
            "7" => "週日",
            _ => "",
        };
        return format!("{} ({})", w, &date_str[5..].replace('-', "/"));
    }
    date_str.to_string()
}

pub fn render_kobo_dashboard(
    district_name: &str,
    updated_at: &str,
    city_data: &Value,
    out_path: &Path,
) -> Result<(), String> {
    let font = load_font()?;
    let mut img = RgbImage::from_pixel(WIDTH, HEIGHT, WHITE);

    let margin = 28i32;
    let inner_w = WIDTH - (margin as u32) * 2;

    // 1. Header & Current Weather Card (y: 28..330)
    draw_border_box(&mut img, margin, 28, inner_w, 302);
    draw_text_mut(
        &mut img,
        BLACK,
        margin + 28,
        46,
        PxScale::from(50.0),
        &font,
        &format!("桃園市 {}", district_name),
    );
    draw_text_mut(
        &mut img,
        DARK_GRAY,
        margin + 28,
        106,
        PxScale::from(24.0),
        &font,
        &format!("更新時間：{}", updated_at),
    );

    let cur = &city_data["current"];
    let temp = cur["temperature_2m"].as_f64().unwrap_or(0.0).round() as i32;
    let feel = cur["apparent_temperature"].as_f64().unwrap_or(0.0).round() as i32;
    let hum = cur["relative_humidity_2m"].as_f64().unwrap_or(0.0).round() as i32;
    let wdir = cur["wind_direction_10m"].as_f64().unwrap_or(0.0);
    let wspd = cur["wind_speed_10m"].as_f64().unwrap_or(0.0).round() as i32;
    let wcode = cur["weather_code"].as_i64().unwrap_or(2);
    let (cond_txt, cond_color) = weather_code_to_text(wcode);

    let sunrise = city_data["daily"]["sunrise"]
        .get(0)
        .and_then(|v| v.as_str())
        .and_then(|s| s.get(11..16))
        .unwrap_or("--:--");
    let sunset = city_data["daily"]["sunset"]
        .get(0)
        .and_then(|v| v.as_str())
        .and_then(|s| s.get(11..16))
        .unwrap_or("--:--");

    // Current temp + condition + wind (left side)
    draw_text_mut(
        &mut img,
        BLACK,
        margin + 26,
        148,
        PxScale::from(106.0),
        &font,
        &format!("{}°", temp),
    );
    draw_text_mut(
        &mut img,
        cond_color,
        margin + 210,
        158,
        PxScale::from(36.0),
        &font,
        cond_txt,
    );
    draw_text_mut(
        &mut img,
        BLACK,
        margin + 210,
        210,
        PxScale::from(28.0),
        &font,
        &format!("體感 {}°  ｜  濕度 {}%", feel, hum),
    );
    draw_wind_arrow(&mut img, margin + 46, 286, wdir, 18.0, BLUE);
    draw_text_mut(
        &mut img,
        BLUE,
        margin + 78,
        268,
        PxScale::from(34.0),
        &font,
        &format!("{} {} km/h", deg_to_compass(wdir), wspd),
    );

    // Vertical divider & Garmin-style Sunrise/Sunset widget on the right side
    let div_x = 718;
    draw_filled_rect_mut(&mut img, Rect::at(div_x, 52).of_size(2, 254), LIGHT_GRAY);
    draw_garmin_sun_widget(&mut img, 876, 158, &font, sunrise, sunset);

    // 2. 7-Day Forecast Card (y: 356..1420)
    let fc_y = 356i32;
    let fc_h = 1064u32;
    draw_border_box(&mut img, margin, fc_y, inner_w, fc_h);
    draw_text_mut(
        &mut img,
        BLACK,
        margin + 28,
        fc_y + 22,
        PxScale::from(36.0),
        &font,
        "未來七天天氣預報（降雨機率・氣溫・風向風速）",
    );
    draw_filled_rect_mut(
        &mut img,
        Rect::at(margin + 20, fc_y + 74).of_size(inner_w - 40, 3),
        BLACK,
    );

    let daily = &city_data["daily"];
    let dates = daily["time"].as_array().cloned().unwrap_or_default();
    let max_ts = daily["temperature_2m_max"].as_array().cloned().unwrap_or_default();
    let min_ts = daily["temperature_2m_min"].as_array().cloned().unwrap_or_default();
    let pops = daily["precipitation_probability_max"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let codes = daily["weather_code"].as_array().cloned().unwrap_or_default();
    let wdirs = daily["wind_direction_10m_dominant"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let wspds = daily["wind_speed_10m_max"]
        .as_array()
        .cloned()
        .unwrap_or_default();

    let mut g_min = 999.0_f64;
    let mut g_max = -999.0_f64;
    for i in 0..dates.len() {
        if let Some(v) = min_ts.get(i).and_then(|x| x.as_f64()) {
            g_min = g_min.min(v);
        }
        if let Some(v) = max_ts.get(i).and_then(|x| x.as_f64()) {
            g_max = g_max.max(v);
        }
    }
    let span = (g_max - g_min).max(1.0);

    let row_start_y = fc_y + 92;
    let row_h = 136i32;

    for i in 0..dates.len().min(7) {
        let ry = row_start_y + (i as i32) * row_h;
        if i > 0 {
            draw_filled_rect_mut(
                &mut img,
                Rect::at(margin + 24, ry - 8).of_size(inner_w - 48, 2),
                LIGHT_GRAY,
            );
        }

        let date_str = dates[i].as_str().unwrap_or("");
        let day_lbl = format_day_label(date_str, i);
        let d_code = codes.get(i).and_then(|x| x.as_i64()).unwrap_or(2);
        let (d_cond, d_color) = weather_code_to_text(d_code);
        let d_pop = pops.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0).round() as i32;
        let t_min = min_ts.get(i).and_then(|x| x.as_f64()).unwrap_or(20.0);
        let t_max = max_ts.get(i).and_then(|x| x.as_f64()).unwrap_or(25.0);
        let d_wdir = wdirs.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0);
        let d_wspd = wspds.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0).round() as i32;

        // Date
        draw_text_mut(&mut img, BLACK, margin + 26, ry + 42, PxScale::from(34.0), &font, &day_lbl);
        // Condition
        draw_text_mut(&mut img, d_color, margin + 265, ry + 42, PxScale::from(34.0), &font, d_cond);
        // Rain %
        draw_text_mut(
            &mut img,
            BLUE,
            margin + 415,
            ry + 42,
            PxScale::from(32.0),
            &font,
            &format!("{}%", d_pop),
        );

        // Min Temp + Bar + Max Temp
        draw_text_mut(
            &mut img,
            BLUE,
            margin + 505,
            ry + 42,
            PxScale::from(32.0),
            &font,
            &format!("{}°", t_min.round() as i32),
        );

        let bar_x = margin + 575;
        let bar_w = 150.0_f64;
        draw_filled_rect_mut(
            &mut img,
            Rect::at(bar_x, ry + 52).of_size(bar_w as u32, 18),
            LIGHT_GRAY,
        );
        let left_px = (((t_min - g_min) / span) * bar_w).round() as i32;
        let fill_w = ((((t_max - t_min) / span) * bar_w).round() as u32).max(18);
        draw_filled_rect_mut(
            &mut img,
            Rect::at(bar_x + left_px, ry + 52).of_size(fill_w, 18),
            RED,
        );

        draw_text_mut(
            &mut img,
            RED,
            margin + 740,
            ry + 42,
            PxScale::from(32.0),
            &font,
            &format!("{}°", t_max.round() as i32),
        );

        // Wind Arrow + Compass + Speed
        draw_wind_arrow(&mut img, margin + 825, ry + 60, d_wdir, 14.0, GREEN);
        draw_text_mut(
            &mut img,
            BLACK,
            margin + 850,
            ry + 42,
            PxScale::from(30.0),
            &font,
            &format!("{} {}", deg_to_compass(d_wdir), d_wspd),
        );
    }

    img.save(out_path)
        .map_err(|e| format!("failed to save kobo dashboard {}: {e}", out_path.display()))
}
