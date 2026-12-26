use serde_json::{Value, json};

use crate::strings::{encode_uri_component, hash};

const PALETTES: [[&str; 3]; 8] = [
    ["#f25f3a", "#2b1a3d", "#ffd9a0"],
    ["#1f6f78", "#f3e9d2", "#0f2a33"],
    ["#e8b23a", "#3b2a1a", "#fff3cf"],
    ["#6a4fb3", "#ff9e80", "#1d1633"],
    ["#2f8f5b", "#e9f5db", "#12301f"],
    ["#d8436b", "#ffe1e6", "#3a0f20"],
    ["#3d6fd6", "#ffd166", "#10204a"],
    ["#c9c2b4", "#d9532c", "#2a2723"],
];

/// The address of a drawn cover, in the sizes that pages expect.
pub fn drawn(seed: &str) -> Value {
    let url = format!("/img/{}.svg", encode_uri_component(seed));
    let sizes = [226, 544].map(|size| json!({ "url": url, "width": size, "height": size }));
    json!({ "thumbnails": sizes })
}

/// A cover for what has none of its own. Same seed, same picture.
pub fn cover_svg(id: &str) -> String {
    let mut state = hash(id).max(1);
    let mut rnd = |n: u32| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state % n
    };
    let [a, b, c] = PALETTES[rnd(PALETTES.len() as u32) as usize];
    let shapes: String = match rnd(4) {
        // Concentric rings
        0 => {
            let (x, y) = (60 + rnd(120), 60 + rnd(120));
            (0..7)
                .map(|i| {
                    let fill = if i % 2 == 1 { a } else { b };
                    format!(r#"<circle cx="{x}" cy="{y}" r="{}" fill="{fill}"/>"#, 210 - i * 30)
                })
                .collect()
        }
        // Quarter-circle tiles
        1 => (0..9)
            .map(|i| {
                let (x, y) = (i % 3 * 80, i / 3 * 80);
                let turn = rnd(4) * 90;
                let fill = if rnd(3) == 0 { c } else { b };
                format!(r#"<path transform="translate({x} {y}) rotate({turn} 40 40)" d="M0 0h80a80 80 0 0 1-80 80z" fill="{fill}"/>"#)
            })
            .collect(),
        // Horizon bands with a sun
        2 => {
            let sun = format!(r#"<circle cx="{}" cy="105" r="{}" fill="{b}"/>"#, 70 + rnd(100), 40 + rnd(30));
            let band = |i: u32| {
                let height = 6.0 + f64::from(i) * 2.6;
                format!(r#"<rect y="{}" width="240" height="{height}" fill="{c}"/>"#, 120 + i * 21)
            };
            sun + &(0..6).map(band).collect::<String>()
        }
        // Diagonal bars
        _ => {
            let width = 14 + rnd(20);
            (0..9)
                .map(|i| {
                    let fill = if i % 3 == 0 { c } else { b };
                    let x = i * 44 - 60;
                    format!(r#"<rect x="{x}" y="-80" width="{width}" height="400" transform="rotate(28 120 120)" fill="{fill}"/>"#)
                })
                .collect()
        }
    };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240" width="544" height="544"><rect width="240" height="240" fill="{a}"/>{shapes}</svg>"#
    )
}
