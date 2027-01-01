//! Unit conversions typed into Start: `10 km to miles`, `72 f in c`.
//! Local arithmetic only; no rates, no network, no resident state.

const UNITS: &[(&str, &str, f64)] = &[
    // length, metres
    ("mm", "mm", 0.001),
    ("cm", "cm", 0.01),
    ("m", "m", 1.0),
    ("metre", "m", 1.0),
    ("metres", "m", 1.0),
    ("meter", "m", 1.0),
    ("meters", "m", 1.0),
    ("km", "km", 1_000.0),
    ("in", "in", 0.0254),
    ("inch", "in", 0.0254),
    ("inches", "in", 0.0254),
    ("ft", "ft", 0.3048),
    ("foot", "ft", 0.3048),
    ("feet", "ft", 0.3048),
    ("yd", "yd", 0.9144),
    ("yard", "yd", 0.9144),
    ("yards", "yd", 0.9144),
    ("mi", "mi", 1609.344),
    ("mile", "mi", 1609.344),
    ("miles", "mi", 1609.344),
    // mass, kilograms
    ("g", "g", 0.001),
    ("kg", "kg", 1.0),
    ("lb", "lb", 0.45359237),
    ("lbs", "lb", 0.45359237),
    ("pound", "lb", 0.45359237),
    ("pounds", "lb", 0.45359237),
    ("oz", "oz", 0.028349523125),
    ("ounce", "oz", 0.028349523125),
    ("ounces", "oz", 0.028349523125),
    // volume, litres
    ("ml", "ml", 0.001),
    ("l", "L", 1.0),
    ("litre", "L", 1.0),
    ("litres", "L", 1.0),
    ("liter", "L", 1.0),
    ("liters", "L", 1.0),
    ("gal", "gal", 3.785411784),
    ("gallon", "gal", 3.785411784),
    ("gallons", "gal", 3.785411784),
    // data, bytes (decimal, as storage is sold)
    ("kb", "KB", 1_000.0),
    ("mb", "MB", 1_000_000.0),
    ("gb", "GB", 1_000_000_000.0),
    ("tb", "TB", 1_000_000_000_000.0),
];

fn family(unit: &str) -> Option<&'static str> {
    Some(match unit {
        "mm" | "cm" | "m" | "km" | "in" | "ft" | "yd" | "mi" => "length",
        "g" | "kg" | "lb" | "oz" => "mass",
        "ml" | "L" | "gal" => "volume",
        "KB" | "MB" | "GB" | "TB" => "data",
        _ => return None,
    })
}

fn unit(name: &str) -> Option<(&'static str, f64)> {
    UNITS.iter().find(|(n, _, _)| *n == name).map(|(_, label, factor)| (*label, *factor))
}

/// Returns `(answer, explanation)`, e.g. `("6.21 mi", "10 km in miles")`.
pub fn convert(query: &str) -> Option<(String, String)> {
    let q = query.trim().to_lowercase().replace('°', "");
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.len() != 4 || !matches!(words[2], "to" | "in" | "=") {
        return None;
    }
    let value: f64 = words[0].replace(',', ".").parse().ok()?;
    if !value.is_finite() {
        return None;
    }
    // Temperature is affine, not a ratio.
    if matches!(words[1], "c" | "celsius") && matches!(words[3], "f" | "fahrenheit") {
        return Some((format!("{} °F", crate::calc::show(value * 9.0 / 5.0 + 32.0, false)), query.trim().to_string()));
    }
    if matches!(words[1], "f" | "fahrenheit") && matches!(words[3], "c" | "celsius") {
        return Some((format!("{} °C", crate::calc::show((value - 32.0) * 5.0 / 9.0, false)), query.trim().to_string()));
    }
    let (from_label, from_factor) = unit(words[1])?;
    let (to_label, to_factor) = unit(words[3])?;
    if family(from_label)? != family(to_label)? {
        return None;
    }
    let answer = value * from_factor / to_factor;
    answer.is_finite().then(|| (format!("{} {to_label}", crate::calc::show(answer, false)), query.trim().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_common_units() {
        assert_eq!(convert("10 km to miles").unwrap().0, "6.2137119224 mi");
        assert_eq!(convert("72 f in c").unwrap().0, "22.2222222222 °C");
        assert_eq!(convert("100 c to f").unwrap().0, "212 °F");
        assert_eq!(convert("1 gb to mb").unwrap().0, "1000 MB");
        assert!(convert("10 km to kg").is_none());
        assert!(convert("hello world").is_none());
    }
}
