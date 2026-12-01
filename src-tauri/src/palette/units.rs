//! The unit converter: "10 km to mi", "10km mi", "72f c", "5 gb in mb",
//! "1,5 saat dakika", "3 kg kaç lb". Without a target unit it shows the
//! usual ones ("10 km" → miles and metres).
//!
//! Units are matched case-insensitively by their symbols and their names
//! in English and Turkish. Data sizes count in 1000s (kB, MB) and the
//! binary ones (KiB, MiB) in 1024s, as Windows' own "GB" means GiB only
//! in Explorer.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dim {
    Length,
    Mass,
    Temperature,
    Volume,
    Speed,
    Data,
    Time,
    Area,
}

struct Unit {
    dim: Dim,
    /// The symbol shown in answers.
    symbol: &'static str,
    /// Everything it can be typed as, lower case.
    names: &'static [&'static str],
    /// Size in the dimension's base unit (temperatures: see `to_base`).
    factor: f64,
}

const fn u(dim: Dim, symbol: &'static str, names: &'static [&'static str], factor: f64) -> Unit {
    Unit { dim, symbol, names, factor }
}

static UNITS: &[Unit] = &[
    // Length, in metres.
    u(Dim::Length, "mm", &["mm", "millimeter", "millimeters", "millimetre", "milimetre"], 0.001),
    u(Dim::Length, "cm", &["cm", "centimeter", "centimeters", "centimetre", "santimetre", "santim"], 0.01),
    u(Dim::Length, "m", &["m", "meter", "meters", "metre", "metres"], 1.0),
    u(Dim::Length, "km", &["km", "kilometer", "kilometers", "kilometre", "kilometres"], 1000.0),
    u(Dim::Length, "in", &["in", "inch", "inches", "inç", "\""], 0.0254),
    u(Dim::Length, "ft", &["ft", "foot", "feet", "fit", "'"], 0.3048),
    u(Dim::Length, "yd", &["yd", "yard", "yards", "yarda"], 0.9144),
    u(Dim::Length, "mi", &["mi", "mile", "miles", "mil"], 1609.344),
    u(Dim::Length, "nmi", &["nmi", "nautical mile", "nautical miles", "deniz mili"], 1852.0),
    // Mass, in kilograms.
    u(Dim::Mass, "mg", &["mg", "milligram", "milligrams", "miligram"], 1e-6),
    u(Dim::Mass, "g", &["g", "gr", "gram", "grams", "gramme"], 0.001),
    u(Dim::Mass, "kg", &["kg", "kilogram", "kilograms", "kilo", "kilos"], 1.0),
    u(Dim::Mass, "t", &["t", "ton", "tons", "tonne", "tonnes"], 1000.0),
    u(Dim::Mass, "oz", &["oz", "ounce", "ounces", "ons"], 0.028349523125),
    u(Dim::Mass, "lb", &["lb", "lbs", "pound", "pounds", "libre"], 0.45359237),
    u(Dim::Mass, "st", &["st", "stone", "stones"], 6.35029318),
    // Temperature (handled apart).
    u(Dim::Temperature, "°C", &["c", "°c", "celsius", "santigrat", "derece"], 0.0),
    u(Dim::Temperature, "°F", &["f", "°f", "fahrenheit"], 0.0),
    u(Dim::Temperature, "K", &["k", "kelvin"], 0.0),
    // Volume, in litres.
    u(Dim::Volume, "ml", &["ml", "milliliter", "milliliters", "millilitre", "mililitre"], 0.001),
    u(Dim::Volume, "l", &["l", "liter", "liters", "litre", "litres", "lt"], 1.0),
    u(Dim::Volume, "m³", &["m3", "m³", "cubic meter", "cubic meters", "metreküp"], 1000.0),
    u(Dim::Volume, "tsp", &["tsp", "teaspoon", "teaspoons", "çay kaşığı"], 0.00492892159375),
    u(Dim::Volume, "tbsp", &["tbsp", "tablespoon", "tablespoons", "yemek kaşığı"], 0.01478676478125),
    u(Dim::Volume, "cup", &["cup", "cups", "bardak"], 0.2365882365),
    u(Dim::Volume, "fl oz", &["floz", "fl oz", "fluid ounce", "fluid ounces"], 0.0295735295625),
    u(Dim::Volume, "pt", &["pt", "pint", "pints"], 0.473176473),
    u(Dim::Volume, "qt", &["qt", "quart", "quarts"], 0.946352946),
    u(Dim::Volume, "gal", &["gal", "gallon", "gallons", "galon"], 3.785411784),
    // Speed, in metres per second.
    u(Dim::Speed, "m/s", &["m/s", "mps", "meters per second"], 1.0),
    u(Dim::Speed, "km/h", &["km/h", "kmh", "kph", "km/sa", "kilometers per hour"], 1.0 / 3.6),
    u(Dim::Speed, "mph", &["mph", "miles per hour"], 0.44704),
    u(Dim::Speed, "kn", &["kn", "knot", "knots", "knot", "deniz mili/saat"], 0.514444444),
    // Data, in bytes.
    u(Dim::Data, "bit", &["bit", "bits"], 0.125),
    u(Dim::Data, "B", &["b", "byte", "bytes", "bayt"], 1.0),
    u(Dim::Data, "kB", &["kb", "kilobyte", "kilobytes", "kilobayt"], 1e3),
    u(Dim::Data, "MB", &["mb", "megabyte", "megabytes", "megabayt"], 1e6),
    u(Dim::Data, "GB", &["gb", "gigabyte", "gigabytes", "gigabayt"], 1e9),
    u(Dim::Data, "TB", &["tb", "terabyte", "terabytes", "terabayt"], 1e12),
    u(Dim::Data, "KiB", &["kib", "kibibyte", "kibibytes"], 1024.0),
    u(Dim::Data, "MiB", &["mib", "mebibyte", "mebibytes"], 1_048_576.0),
    u(Dim::Data, "GiB", &["gib", "gibibyte", "gibibytes"], 1_073_741_824.0),
    u(Dim::Data, "TiB", &["tib", "tebibyte", "tebibytes"], 1_099_511_627_776.0),
    // Time, in seconds.
    u(Dim::Time, "ms", &["ms", "millisecond", "milliseconds", "milisaniye"], 0.001),
    u(Dim::Time, "s", &["s", "sec", "secs", "second", "seconds", "sn", "saniye"], 1.0),
    u(Dim::Time, "min", &["min", "mins", "minute", "minutes", "dk", "dakika"], 60.0),
    u(Dim::Time, "h", &["h", "hr", "hrs", "hour", "hours", "sa", "saat"], 3600.0),
    u(Dim::Time, "d", &["d", "day", "days", "gün", "gun"], 86_400.0),
    u(Dim::Time, "wk", &["wk", "week", "weeks", "hafta"], 604_800.0),
    u(Dim::Time, "yr", &["yr", "year", "years", "yıl", "yil", "sene"], 31_557_600.0),
    // Area, in square metres.
    u(Dim::Area, "m²", &["m2", "m²", "sqm", "square meter", "square meters", "metrekare"], 1.0),
    u(Dim::Area, "km²", &["km2", "km²", "square kilometer", "square kilometers", "kilometrekare"], 1e6),
    u(Dim::Area, "ft²", &["ft2", "ft²", "sqft", "square foot", "square feet"], 0.09290304),
    u(Dim::Area, "ha", &["ha", "hectare", "hectares", "hektar"], 1e4),
    u(Dim::Area, "ac", &["ac", "acre", "acres", "dönüm"], 4046.8564224),
];

/// What a unit is usually wanted in, when no target is typed.
fn usual(symbol: &str) -> &'static [&'static str] {
    match symbol {
        "km" => &["mi", "m"],
        "mi" => &["km"],
        "m" => &["ft", "cm"],
        "cm" => &["in", "mm"],
        "mm" => &["in"],
        "in" => &["cm"],
        "ft" => &["m"],
        "yd" => &["m"],
        "kg" => &["lb", "g"],
        "lb" => &["kg"],
        "g" => &["oz"],
        "oz" => &["g"],
        "°C" => &["°F", "K"],
        "°F" => &["°C"],
        "K" => &["°C"],
        "l" => &["gal", "ml"],
        "ml" => &["fl oz", "tsp"],
        "gal" => &["l"],
        "km/h" => &["mph", "m/s"],
        "mph" => &["km/h"],
        "m/s" => &["km/h"],
        "GB" => &["MB", "GiB"],
        "MB" => &["kB", "MiB"],
        "TB" => &["GB", "TiB"],
        "GiB" => &["GB"],
        "h" => &["min"],
        "min" => &["s", "h"],
        "d" => &["h"],
        "wk" => &["d"],
        "yr" => &["d"],
        "m²" => &["ft²"],
        "ha" => &["m²", "ac"],
        _ => &[],
    }
}

fn find(name: &str) -> Option<&'static Unit> {
    let n = name.trim().to_lowercase();
    UNITS.iter().find(|u| u.names.contains(&n.as_str()))
}

fn by_symbol(symbol: &str) -> Option<&'static Unit> {
    UNITS.iter().find(|u| u.symbol == symbol)
}

fn to_base(v: f64, unit: &Unit) -> f64 {
    match (unit.dim, unit.symbol) {
        (Dim::Temperature, "°F") => (v - 32.0) * 5.0 / 9.0,
        (Dim::Temperature, "K") => v - 273.15,
        (Dim::Temperature, _) => v,
        _ => v * unit.factor,
    }
}

fn from_base(v: f64, unit: &Unit) -> f64 {
    match (unit.dim, unit.symbol) {
        (Dim::Temperature, "°F") => v * 9.0 / 5.0 + 32.0,
        (Dim::Temperature, "K") => v + 273.15,
        (Dim::Temperature, _) => v,
        _ => v / unit.factor,
    }
}

/// One answer: the number in the target unit, and both as text.
#[derive(Clone, Debug, PartialEq)]
pub struct Conversion {
    pub value: f64,
    /// "6.2137 mi"
    pub answer: String,
    /// "10 km"
    pub question: String,
}

/// Words between the amount and the target: "to", "in", "kaç", "=", "->".
const JOINERS: [&str; 8] = ["to", "in", "into", "as", "kaç", "kac", "->", "="];

/// The conversions `text` asks for, if it is one.
pub fn convert(text: &str) -> Vec<Conversion> {
    let Some((value, rest)) = leading_number(text.trim()) else { return Vec::new() };
    let rest = rest.trim();
    if rest.is_empty() {
        return Vec::new();
    }
    // Split the rest into "from" and "to": by a joiner word, else try every
    // split point ("km mi", "nautical miles km").
    let words: Vec<&str> = rest.split_whitespace().collect();
    let mut pairs: Vec<(String, Option<String>)> = Vec::new();
    if let Some(i) = words.iter().position(|w| JOINERS.contains(&w.to_lowercase().as_str())) {
        pairs.push((words[..i].join(" "), Some(words[i + 1..].join(" "))));
    } else {
        pairs.push((words.join(" "), None));
        for i in 1..words.len() {
            pairs.push((words[..i].join(" "), Some(words[i..].join(" "))));
        }
    }
    for (from, to) in pairs {
        let Some(src) = find(&from) else { continue };
        match to.as_deref().map(str::trim) {
            Some(t) if !t.is_empty() => {
                if let Some(dst) = find(t).filter(|d| d.dim == src.dim && d.symbol != src.symbol) {
                    return vec![answer(value, src, dst)];
                }
            }
            Some(_) => {}
            None => {
                return usual(src.symbol).iter().filter_map(|s| by_symbol(s)).map(|dst| answer(value, src, dst)).collect();
            }
        }
    }
    Vec::new()
}

fn answer(value: f64, src: &Unit, dst: &Unit) -> Conversion {
    let out = from_base(to_base(value, src), dst);
    Conversion {
        value: out,
        answer: format!("{} {}", format_number(out), dst.symbol),
        question: format!("{} {}", format_number(value), src.symbol),
    }
}

/// "12", "1,5", "-3.25", "1e3" at the start, and what follows. A unit may
/// touch the number ("10km", "72f").
fn leading_number(s: &str) -> Option<(f64, &str)> {
    let bytes = s.as_bytes();
    let mut end = 0;
    let mut seen_digit = false;
    let mut seen_point = false;
    while end < bytes.len() {
        let c = bytes[end] as char;
        if c.is_ascii_digit() {
            seen_digit = true;
        } else if (c == '.' || c == ',') && !seen_point && bytes.get(end + 1).is_some_and(|b| b.is_ascii_digit()) {
            seen_point = true;
        } else if c == '-' && end == 0 {
        } else {
            break;
        }
        end += 1;
    }
    if !seen_digit {
        return None;
    }
    let num: String = s[..end].chars().map(|c| if c == ',' { '.' } else { c }).collect();
    Some((num.parse().ok()?, &s[end..]))
}

/// Up to 6 significant decimals, no trailing zeros.
pub fn format_number(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let a = v.abs();
    if !(1e-6..1e15).contains(&a) {
        return format!("{v:.4e}");
    }
    let decimals = if a >= 1000.0 { 2 } else if a >= 1.0 { 4 } else { 6 };
    let s = format!("{v:.decimals$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if s == "-0" {
        "0".into()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(s: &str) -> Option<String> {
        convert(s).first().map(|c| c.answer.clone())
    }

    #[test]
    fn common() {
        assert_eq!(one("10 km to mi").as_deref(), Some("6.2137 mi"));
        assert_eq!(one("10km mi").as_deref(), Some("6.2137 mi"));
        assert_eq!(one("72f c").as_deref(), Some("22.2222 °C"));
        assert_eq!(one("100 c in f").as_deref(), Some("212 °F"));
        assert_eq!(one("0 c k").as_deref(), Some("273.15 K"));
        assert_eq!(one("5 gb mb").as_deref(), Some("5000 MB"));
        assert_eq!(one("1 gib mib").as_deref(), Some("1024 MiB"));
        assert_eq!(one("1,5 saat dakika").as_deref(), Some("90 min"));
        assert_eq!(one("3 kg kaç lb").as_deref(), Some("6.6139 lb"));
        assert_eq!(one("100 km/h mph").as_deref(), Some("62.1371 mph"));
        assert_eq!(one("2 nautical miles km").as_deref(), Some("3.704 km"));
    }

    #[test]
    fn usual_targets() {
        let all: Vec<String> = convert("10 km").into_iter().map(|c| c.answer).collect();
        assert_eq!(all, vec!["6.2137 mi", "10000 m"]);
    }

    #[test]
    fn not_conversions() {
        assert!(convert("10 km to kg").is_empty());
        assert!(convert("chrome").is_empty());
        assert!(convert("12").is_empty());
        assert!(convert("2 apples").is_empty());
        assert!(convert("10 km km").is_empty());
    }
}
