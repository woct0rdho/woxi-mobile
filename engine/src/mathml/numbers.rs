//! Display-only number formatting mirrored from `woxi` 0.5.0 (`pub(crate)`).
//! Remove once upstream exposes `display_boxes` / `strip_number_precision_markers`.

use woxi::functions::math_ast::plain_bigfloat_digits;
use woxi::syntax::Expr;

pub(super) fn strip_number_precision_markers(expr: &Expr) -> Expr {
    match expr {
        Expr::String(s) => {
            let display = precision_number_display(s).unwrap_or_else(|| s.clone());
            match scientific_string_to_box(&display) {
                Some(boxed) => boxed,
                None => Expr::String(group_digits_str(&display)),
            }
        }
        Expr::List(items) => Expr::List(
            items
                .iter()
                .map(strip_number_precision_markers)
                .collect::<Vec<_>>()
                .into(),
        ),
        Expr::FunctionCall { name, args } => Expr::FunctionCall {
            name: name.clone(),
            args: args
                .iter()
                .map(strip_number_precision_markers)
                .collect::<Vec<_>>()
                .into(),
        },
        other => other.clone(),
    }
}

fn scientific_string_to_box(s: &str) -> Option<Expr> {
    let idx = s.find("*^")?;
    let mantissa = &s[..idx];
    let exp = &s[idx + 2..];
    if mantissa.is_empty() || exp.is_empty() {
        return None;
    }
    let exp_digits = exp.strip_prefix('-').unwrap_or(exp);
    if exp_digits.is_empty() || !exp_digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(Expr::FunctionCall {
        name: "RowBox".to_string(),
        args: vec![Expr::List(
            vec![
                Expr::String(mantissa.to_string()),
                Expr::String(" \u{00D7} ".to_string()),
                Expr::FunctionCall {
                    name: "SuperscriptBox".to_string(),
                    args: vec![
                        Expr::String("10".to_string()),
                        Expr::String(exp.to_string()),
                    ]
                    .into(),
                },
            ]
            .into(),
        )]
        .into(),
    })
}

fn bigfloat_shown_digits(digits: &str, prec: f64) -> usize {
    let body = digits.split('e').next().unwrap_or(digits);
    let significant: String = body
        .chars()
        .filter(char::is_ascii_digit)
        .skip_while(|c| *c == '0')
        .take(17)
        .collect();
    let mantissa = match significant.split_at_checked(1) {
        Some((first, rest)) if !first.is_empty() => {
            format!("{first}.{rest}").parse::<f64>().unwrap_or(1.0)
        }
        _ => 1.0,
    };
    ((prec - mantissa.log10() - 1e-9).ceil() as i64).max(1) as usize
}

fn precision_number_display(token: &str) -> Option<String> {
    if !token.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return None;
    }
    let tick = token.find('`')?;
    let prev = token[..tick].chars().next_back()?;
    if !(prev.is_ascii_digit() || prev == '.') {
        return None;
    }
    let mantissa = &token[..tick];
    let after = &token[tick + 1..];
    let after = after.strip_prefix('`').unwrap_or(after);
    let spec_end = after
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(after.len());
    let prec_spec = &after[..spec_end];
    let suffix = &after[spec_end..];
    let body = match prec_spec.parse::<f64>() {
        Ok(prec) => round_significant(mantissa, bigfloat_shown_digits(mantissa, prec)),
        Err(_) => drop_trailing_frac_zeros(&round_significant(mantissa, 6)),
    };
    Some(format!("{body}{suffix}"))
}

pub(super) fn round_significant(mantissa: &str, prec: usize) -> String {
    let prec = prec.max(1);
    let mantissa = &*plain_bigfloat_digits(mantissa);
    let (int_s, frac_s) = match mantissa.find('.') {
        Some(i) => (&mantissa[..i], &mantissa[i + 1..]),
        None => (mantissa, ""),
    };
    let digits: Vec<u8> = int_s
        .chars()
        .chain(frac_s.chars())
        .filter_map(|c| c.to_digit(10).map(|d| d as u8))
        .collect();
    let point_pos = int_s.chars().filter(char::is_ascii_digit).count() as isize;
    let Some(fs) = digits.iter().position(|&d| d != 0) else {
        return "0.".to_string();
    };
    let avail = digits.len() - fs;
    let keep = prec.min(avail);
    let mut kept = digits[fs..fs + keep].to_vec();
    let mut lead_exp = point_pos - 1 - fs as isize;
    if keep < avail && digits[fs + keep] >= 5 {
        let mut i = kept.len();
        loop {
            if i == 0 {
                kept.insert(0, 1);
                kept.truncate(prec);
                lead_exp += 1;
                break;
            }
            i -= 1;
            if kept[i] == 9 {
                kept[i] = 0;
            } else {
                kept[i] += 1;
                break;
            }
        }
    }
    kept.resize(prec, 0);
    let m = kept.len() as isize;
    let tail_exp = lead_exp - (m - 1);
    let digit_at = |exp: isize| -> char {
        if (tail_exp..=lead_exp).contains(&exp) {
            (b'0' + kept[(lead_exp - exp) as usize]) as char
        } else {
            '0'
        }
    };
    let mut int_str = String::new();
    for exp in (0..=lead_exp.max(0)).rev() {
        int_str.push(digit_at(exp));
    }
    let mut frac_str = String::new();
    if tail_exp < 0 {
        for exp in (tail_exp..=-1).rev() {
            frac_str.push(digit_at(exp));
        }
    }
    format!("{int_str}.{frac_str}")
}

pub(super) fn drop_trailing_frac_zeros(s: &str) -> String {
    match s.split_once('.') {
        Some((int_s, frac_s)) => format!("{int_s}.{}", frac_s.trim_end_matches('0')),
        None => s.to_string(),
    }
}

pub(super) fn group_digits_str(s: &str) -> String {
    let (sign, rest) = match s.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", s),
    };
    let (int_part, frac) = match rest.find('.') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    if int_part.is_empty()
        || !int_part.bytes().all(|b| b.is_ascii_digit())
        || !frac.bytes().all(|b| b == b'.' || b.is_ascii_digit())
        || frac.bytes().filter(|&b| b == b'.').count() > 1
        || int_part.len() < 5
    {
        return s.to_string();
    }
    let n = int_part.len();
    let first = match n % 3 {
        0 => 3,
        r => r,
    };
    let mut grouped = String::with_capacity(n + n / 3);
    grouped.push_str(&int_part[..first]);
    let mut i = first;
    while i < n {
        grouped.push('\u{2009}');
        grouped.push_str(&int_part[i..i + 3]);
        i += 3;
    }
    format!("{sign}{grouped}{frac}")
}

/// Formats an integer, big integer, or finite machine real in `base` (`2..=36`) as
/// `(is_negative, unsigned_lowercase_digits)`. Mirrors Woxi's private `base_form_digits`
/// (with `BigInteger` support) because Woxi 0.5.0's `expr_to_box_form` leaves `BaseForm`
/// unformatted.
pub(super) fn format_base_form_digits(value: &Expr, base: i128) -> Option<(bool, String)> {
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if !(2..=36).contains(&base) {
        return None;
    }
    match value {
        Expr::Integer(n) => Some((*n < 0, u128_to_radix(n.unsigned_abs(), base as u128))),
        Expr::BigInteger(n) => {
            let s = n.to_str_radix(base as u32);
            match s.strip_prefix('-') {
                Some(rest) => Some((true, rest.to_string())),
                None => Some((false, s)),
            }
        }
        Expr::Real(r) => {
            if !r.is_finite() || r.abs() >= 1e15 {
                return None;
            }
            let neg = r.is_sign_negative() && *r != 0.0;
            let abs = r.abs();
            let int_val = abs.trunc() as u128;
            let mut frac = abs.fract();
            let mut out = u128_to_radix(int_val, base as u128);
            // Match Woxi's ~6 significant decimal digits of fractional precision.
            let max_frac = ((6.0 * 10.0_f64.ln()) / (base as f64).ln()).ceil() as usize;
            let max_frac = max_frac.clamp(1, 24);
            let mut frac_buf = String::with_capacity(max_frac);
            for _ in 0..max_frac {
                frac *= base as f64;
                let d = (frac.floor() as usize).min((base - 1) as usize);
                frac_buf.push(DIGITS[d] as char);
                frac -= d as f64;
                if frac <= 1e-12 {
                    break;
                }
            }
            let trimmed = frac_buf.trim_end_matches('0');
            if !trimmed.is_empty() {
                out.push('.');
                out.push_str(trimmed);
            }
            Some((neg, out))
        }
        _ => None,
    }
}

fn u128_to_radix(mut value: u128, base: u128) -> String {
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if value == 0 {
        return "0".to_string();
    }
    let mut out = Vec::new();
    while value > 0 {
        out.push(DIGITS[(value % base) as usize]);
        value /= base;
    }
    out.reverse();
    String::from_utf8(out).unwrap()
}
