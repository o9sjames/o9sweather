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
const DARK_GRAY: Rgb<u8> = Rgb([45, 55, 72]);
const LIGHT_GRAY: Rgb<u8> = Rgb([210, 210, 210]);
const BLUE: Rgb<u8> = Rgb([0, 68, 204]);
const RED: Rgb<u8> = Rgb([204, 34, 0]);
const ORANGE: Rgb<u8> = Rgb([234, 88, 12]);
const GREEN: Rgb<u8> = Rgb([22, 128, 61]);

fn find_cjk_font_recursive(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let mut fallback: Option<PathBuf> = None;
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
                if lower.contains("bold") {
                    return Some(path);
                }
                fallback = Some(path);
            }
        }
    }
    fallback
}

fn load_font() -> Result<FontVec, String> {
    let candidates = [
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Bold.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "C:\\Windows\\Fonts\\msjhbd.ttc",
        "C:\\Windows\\Fonts\\msjh.ttc",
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

fn weather_code_to_short(code: i64) -> (&'static str, Rgb<u8>) {
    match code {
        0 => ("晴朗", ORANGE),
        1 | 2 => ("多雲", DARK_GRAY),
        3 => ("陰天", DARK_GRAY),
        45 | 48 => ("有霧", DARK_GRAY),
        51..=57 => ("小雨", BLUE),
        61..=67 => ("有雨", BLUE),
        80..=82 => ("陣雨", BLUE),
        95..=99 => ("雷雨", RED),
        _ => ("多雲", DARK_GRAY),
    }
}

fn deg_to_short_compass(deg: f64) -> &'static str {
    let dirs = ["北", "東北", "東", "東南", "南", "西南", "西", "西北"];
    let idx = (((deg % 360.0) + 360.0) % 360.0 / 45.0).round() as usize % 8;
    dirs[idx]
}

fn draw_wind_arrow(img: &mut RgbImage, cx: i32, cy: i32, deg: f64, radius: f64, color: Rgb<u8>) {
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
    // 1. Wide shallow curved horizon arc
    let half_w = 148i32;
    let mut prev: Option<(f32, f32)> = None;
    for dx in (-half_w..=half_w).step_by(4) {
        let norm = (dx as f32) / (half_w as f32);
        let y = (arc_y as f32) + 26.0 * norm * norm;
        let x = (cx + dx) as f32;
        if let Some((px, py)) = prev {
            for t in [-2.0_f32, -1.0, 0.0, 1.0, 2.0] {
                draw_line_segment_mut(img, (px, py + t), (x, y + t), BLACK);
            }
        }
        prev = Some((x, y));
    }

    // 2. Sun with rays peeking behind cloud
    let sun_cx = cx - 32;
    let sun_cy = arc_y - 48;
    let sun_color = Rgb([245, 158, 11]);
    draw_filled_circle_mut(img, (sun_cx, sun_cy), 24, sun_color);
    let rays = [
        (0.0_f32, -32.0_f32, 0.0_f32, -44.0_f32),
        (-24.0, -24.0, -34.0, -34.0),
        (24.0, -24.0, 34.0, -34.0),
        (-32.0, 0.0, -44.0, 0.0),
    ];
    for (x1, y1, x2, y2) in rays {
        for off in [-1.5_f32, 0.0, 1.5] {
            draw_line_segment_mut(
                img,
                (sun_cx as f32 + x1 + off, sun_cy as f32 + y1),
                (sun_cx as f32 + x2 + off, sun_cy as f32 + y2),
                ORANGE,
            );
        }
    }

    // Cloud foreground
    let cl_y = arc_y - 24;
    let puffs = [
        (cx - 18, cl_y - 4, 24),
        (cx + 12, cl_y - 10, 30),
        (cx + 42, cl_y + 4, 20),
    ];
    for &(px, py, r) in &puffs {
        draw_filled_circle_mut(img, (px, py), r + 4, BLACK);
    }
    draw_filled_rect_mut(img, Rect::at(cx - 42, cl_y - 4).of_size(104, 30), BLACK);
    for &(px, py, r) in &puffs {
        draw_filled_circle_mut(img, (px, py), r, WHITE);
    }
    draw_filled_rect_mut(img, Rect::at(cx - 38, cl_y).of_size(96, 24), WHITE);
    draw_hollow_circle_mut(img, (cx - 18, cl_y - 4), 24, BLACK);

    // 3. Large Garmin-style pill bar below arc: 06:25 | 17:05
    let bar_w = 336u32;
    let bar_h = 80u32;
    let bar_x = cx - (bar_w as i32) / 2;
    let bar_y = arc_y + 44;

    draw_filled_rect_mut(img, Rect::at(bar_x, bar_y).of_size(bar_w, bar_h), BLACK);
    draw_filled_rect_mut(
        img,
        Rect::at(bar_x + 4, bar_y + 4).of_size(bar_w - 8, bar_h - 8),
        WHITE,
    );
    draw_filled_rect_mut(img, Rect::at(cx - 2, bar_y + 10).of_size(4, bar_h - 20), BLACK);

    draw_text_mut(
        img,
        ORANGE,
        bar_x + 18,
        bar_y + 15,
        PxScale::from(50.0),
        font,
        sunrise,
    );
    draw_text_mut(
        img,
        RED,
        cx + 18,
        bar_y + 15,
        PxScale::from(50.0),
        font,
        sunset,
    );

    draw_text_mut(
        img,
        DARK_GRAY,
        bar_x + 48,
        bar_y + 88,
        PxScale::from(34.0),
        font,
        "日出",
    );
    draw_text_mut(
        img,
        DARK_GRAY,
        cx + 52,
        bar_y + 88,
        PxScale::from(34.0),
        font,
        "日沒",
    );
}

fn draw_border_box(img: &mut RgbImage, x: i32, y: i32, w: u32, h: u32) {
    for t in 0..3 {
        draw_hollow_rect_mut(
            img,
            Rect::at(x + t, y + t).of_size(w - (t as u32) * 2, h - (t as u32) * 2),
            BLACK,
        );
    }
}

fn format_day_parts(date_str: &str, idx: usize) -> (String, String) {
    let md = date_str.get(5..).unwrap_or(date_str).replace('-', "/");
    if idx == 0 {
        return ("今天".to_string(), md);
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
        return (w.to_string(), md);
    }
    (date_str.to_string(), String::new())
}

pub fn render_kobo_dashboard(
    district_name: &str,
    updated_at: &str,
    city_data: &Value,
    out_path: &Path,
) -> Result<(), String> {
    let font = load_font()?;
    let mut img = RgbImage::from_pixel(WIDTH, HEIGHT, WHITE);

    let margin = 16i32;
    let inner_w = WIDTH - (margin as u32) * 2;

    // 1. Header & Current Weather Card (y: 16..420)
    draw_border_box(&mut img, margin, 16, inner_w, 404);
    draw_text_mut(
        &mut img,
        BLACK,
        margin + 20,
        30,
        PxScale::from(68.0),
        &font,
        &format!("桃園 {}", district_name),
    );
    let short_upd = updated_at.get(5..).unwrap_or(updated_at);
    draw_text_mut(
        &mut img,
        DARK_GRAY,
        margin + 24,
        106,
        PxScale::from(34.0),
        &font,
        &format!("更新 {}", short_upd),
    );

    let cur = &city_data["current"];
    let temp = cur["temperature_2m"].as_f64().unwrap_or(0.0).round() as i32;
    let feel = cur["apparent_temperature"].as_f64().unwrap_or(0.0).round() as i32;
    let hum = cur["relative_humidity_2m"].as_f64().unwrap_or(0.0).round() as i32;
    let wdir = cur["wind_direction_10m"].as_f64().unwrap_or(0.0);
    let wspd = cur["wind_speed_10m"].as_f64().unwrap_or(0.0).round() as i32;
    let wcode = cur["weather_code"].as_i64().unwrap_or(2);
    let (cond_txt, cond_color) = weather_code_to_short(wcode);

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

    // Huge current temperature + condition + wind (left side)
    draw_text_mut(
        &mut img,
        BLACK,
        margin + 18,
        148,
        PxScale::from(166.0),
        &font,
        &format!("{}°", temp),
    );
    draw_text_mut(
        &mut img,
        cond_color,
        margin + 290,
        166,
        PxScale::from(58.0),
        &font,
        cond_txt,
    );
    draw_text_mut(
        &mut img,
        BLACK,
        margin + 290,
        236,
        PxScale::from(38.0),
        &font,
        &format!("體感{}° 濕度{}%", feel, hum),
    );
    draw_wind_arrow(&mut img, margin + 44, 360, wdir, 22.0, BLUE);
    draw_text_mut(
        &mut img,
        BLUE,
        margin + 80,
        336,
        PxScale::from(48.0),
        &font,
        &format!("{}風 {} km/h", deg_to_short_compass(wdir), wspd),
    );

    // Vertical divider & Garmin-style Sunrise/Sunset widget on right side
    draw_filled_rect_mut(&mut img, Rect::at(676, 36).of_size(3, 364), LIGHT_GRAY);
    draw_garmin_sun_widget(&mut img, 864, 168, &font, sunrise, sunset);

    // 2. 7-Day Forecast Card (y: 436..1432)
    let fc_y = 436i32;
    let fc_h = 996u32;
    draw_border_box(&mut img, margin, fc_y, inner_w, fc_h);
    draw_text_mut(
        &mut img,
        BLACK,
        margin + 20,
        fc_y + 14,
        PxScale::from(48.0),
        &font,
        "未來七天預報",
    );
    draw_text_mut(
        &mut img,
        DARK_GRAY,
        696,
        fc_y + 26,
        PxScale::from(32.0),
        &font,
        "降雨 / 氣溫 / 風向",
    );
    draw_filled_rect_mut(
        &mut img,
        Rect::at(margin + 16, fc_y + 74).of_size(inner_w - 32, 3),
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

    let row_start_y = fc_y + 88;
    let row_h = 128i32;

    for i in 0..dates.len().min(7) {
        let ry = row_start_y + (i as i32) * row_h;
        if i > 0 {
            draw_filled_rect_mut(
                &mut img,
                Rect::at(margin + 18, ry - 4).of_size(inner_w - 36, 2),
                LIGHT_GRAY,
            );
        }

        let date_str = dates[i].as_str().unwrap_or("");
        let (day_main, day_sub) = format_day_parts(date_str, i);
        let d_code = codes.get(i).and_then(|x| x.as_i64()).unwrap_or(2);
        let (d_cond, d_color) = weather_code_to_short(d_code);
        let d_pop = pops.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0).round() as i32;
        let t_min = min_ts.get(i).and_then(|x| x.as_f64()).unwrap_or(20.0);
        let t_max = max_ts.get(i).and_then(|x| x.as_f64()).unwrap_or(25.0);
        let d_wdir = wdirs.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0);
        let d_wspd = wspds.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0).round() as i32;

        // Date (2 stacked big lines)
        draw_text_mut(&mut img, BLACK, margin + 18, ry + 18, PxScale::from(50.0), &font, &day_main);
        draw_text_mut(&mut img, DARK_GRAY, margin + 22, ry + 76, PxScale::from(34.0), &font, &day_sub);

        // Condition
        draw_text_mut(&mut img, d_color, 198, ry + 38, PxScale::from(48.0), &font, d_cond);

        // Rain %
        draw_text_mut(
            &mut img,
            BLUE,
            345,
            ry + 38,
            PxScale::from(48.0),
            &font,
            &format!("{}%", d_pop),
        );

        // Min Temp + Bar + Max Temp
        draw_text_mut(
            &mut img,
            BLUE,
            468,
            ry + 38,
            PxScale::from(48.0),
            &font,
            &format!("{}°", t_min.round() as i32),
        );

        let bar_x = 562;
        let bar_w = 100.0_f64;
        draw_filled_rect_mut(
            &mut img,
            Rect::at(bar_x, ry + 52).of_size(bar_w as u32, 24),
            LIGHT_GRAY,
        );
        let left_px = (((t_min - g_min) / span) * bar_w).round() as i32;
        let fill_w = ((((t_max - t_min) / span) * bar_w).round() as u32).max(20);
        draw_filled_rect_mut(
            &mut img,
            Rect::at(bar_x + left_px, ry + 52).of_size(fill_w, 24),
            RED,
        );

        draw_text_mut(
            &mut img,
            RED,
            676,
            ry + 38,
            PxScale::from(48.0),
            &font,
            &format!("{}°", t_max.round() as i32),
        );

        // Wind Arrow + Compass + Speed
        draw_wind_arrow(&mut img, 800, ry + 62, d_wdir, 18.0, GREEN);
        draw_text_mut(
            &mut img,
            BLACK,
            828,
            ry + 40,
            PxScale::from(44.0),
            &font,
            &format!("{} {}", deg_to_short_compass(d_wdir), d_wspd),
        );
    }

    img.save(out_path)
        .map_err(|e| format!("failed to save kobo dashboard {}: {e}", out_path.display()))
}
