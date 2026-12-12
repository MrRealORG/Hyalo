//! Calculator widget state (iOS Calculator behaviour: immediate execution, AC/C, ±, %).
//! Keys: '0'..'9', '.', '+', '-', '*', '/', '=', 'C' (clear), 'n' (±), '%', 'b' (backspace).

#[derive(Debug, Clone, PartialEq)]
pub struct Calc {
    /// What the display shows.
    pub display: String,
    /// Small line above the display ("12 ×").
    pub expr: String,
    acc: Option<f64>,
    op: Option<char>,
    /// The display holds a number being typed (vs. a result).
    typing: bool,
    /// Last op and operand, for repeated "=".
    last: Option<(char, f64)>,
}

impl Default for Calc {
    fn default() -> Self {
        Calc { display: "0".into(), expr: String::new(), acc: None, op: None, typing: false, last: None }
    }
}

pub fn op_symbol(op: char) -> &'static str {
    match op {
        '+' => "+",
        '-' => "−",
        '*' => "×",
        '/' => "÷",
        _ => "",
    }
}

/// Formats a result like the iOS calculator: up to 9 significant digits, no trailing zeros,
/// scientific notation for very large / small values.
pub fn format(v: f64) -> String {
    if !v.is_finite() {
        return "Error".into();
    }
    if v == 0.0 {
        return "0".into();
    }
    let a = v.abs();
    if a >= 1e9 || a < 1e-8 {
        let s = format!("{:.5e}", v);
        // 1.23450e12 -> 1.2345e12
        if let Some((m, e)) = s.split_once('e') {
            let m = if m.contains('.') { m.trim_end_matches('0').trim_end_matches('.') } else { m };
            return format!("{m}e{e}");
        }
        return s;
    }
    let int_digits = (a.log10().floor() as i32 + 1).max(1);
    let dec = (9 - int_digits).clamp(0, 8) as usize;
    let s = format!("{:.*}", dec, v);
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if s == "-0" {
        "0".into()
    } else {
        s
    }
}

fn apply(a: f64, op: char, b: f64) -> f64 {
    match op {
        '+' => a + b,
        '-' => a - b,
        '*' => a * b,
        '/' => {
            if b == 0.0 {
                f64::NAN
            } else {
                a / b
            }
        }
        _ => b,
    }
}

impl Calc {
    fn value(&self) -> f64 {
        self.display.replace(',', "").parse().unwrap_or(0.0)
    }

    /// "AC" when there is nothing typed to clear, "C" otherwise (shown on the clear key).
    pub fn clear_label(&self) -> &'static str {
        if self.typing && self.display != "0" {
            "C"
        } else {
            "AC"
        }
    }

    pub fn press(&mut self, k: char) {
        if self.display == "Error" && k != 'C' {
            *self = Calc::default();
        }
        match k {
            '0'..='9' => {
                if !self.typing || self.display == "0" {
                    self.display = k.to_string();
                } else if self.display.chars().filter(|c| c.is_ascii_digit()).count() < 9 {
                    self.display.push(k);
                }
                self.typing = true;
            }
            '.' => {
                if !self.typing {
                    self.display = "0.".into();
                    self.typing = true;
                } else if !self.display.contains('.') {
                    self.display.push('.');
                }
            }
            'b' => {
                if self.typing {
                    self.display.pop();
                    if self.display.is_empty() || self.display == "-" {
                        self.display = "0".into();
                    }
                }
            }
            'n' => {
                if self.display.starts_with('-') {
                    self.display.remove(0);
                } else if self.display != "0" {
                    self.display.insert(0, '-');
                }
            }
            '%' => {
                let v = self.value() / 100.0;
                self.display = format(v);
                self.typing = false;
            }
            '+' | '-' | '*' | '/' => {
                let v = self.value();
                if let (Some(a), Some(op), true) = (self.acc, self.op, self.typing) {
                    let r = apply(a, op, v);
                    self.display = format(r);
                    self.acc = Some(r);
                } else if self.acc.is_none() || self.typing || self.op.is_none() {
                    self.acc = Some(v);
                }
                self.op = Some(k);
                self.typing = false;
                self.expr = format!("{} {}", format(self.acc.unwrap_or(v)), op_symbol(k));
            }
            '=' => {
                let v = self.value();
                match (self.acc, self.op) {
                    (Some(a), Some(op)) => {
                        let b = if self.typing { v } else { v };
                        let r = apply(a, op, b);
                        self.expr = format!("{} {} {} =", format(a), op_symbol(op), format(b));
                        self.display = format(r);
                        self.last = Some((op, b));
                        self.acc = None;
                        self.op = None;
                    }
                    (None, None) => {
                        if let Some((op, b)) = self.last {
                            let r = apply(v, op, b);
                            self.expr = format!("{} {} {} =", format(v), op_symbol(op), format(b));
                            self.display = format(r);
                        }
                    }
                    _ => {}
                }
                self.typing = false;
            }
            'C' => {
                if self.typing && self.display != "0" {
                    self.display = "0".into();
                    self.typing = false;
                } else {
                    *self = Calc::default();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(keys: &str) -> String {
        let mut c = Calc::default();
        for k in keys.chars() {
            c.press(k);
        }
        c.display
    }
    #[test]
    fn basics() {
        assert_eq!(run("12+30="), "42");
        assert_eq!(run("2*3+4="), "10"); // immediate execution, like iOS's portrait mode
        assert_eq!(run("10/4="), "2.5");
        assert_eq!(run("1/0="), "Error");
        assert_eq!(run("5+=="), "15"); // 5+5, then +5 again
        assert_eq!(run("50%"), "0.5");
        assert_eq!(run("7n"), "-7");
        assert_eq!(run("1.2.3"), "1.23");
        assert_eq!(run("123b"), "12");
        assert_eq!(run("99C"), "0");
        assert_eq!(format(1.0 / 3.0), "0.33333333");
        assert_eq!(format(123456789012.0), "1.23457e11");
        let mut c = Calc::default();
        c.press('8');
        c.press('*');
        assert_eq!(c.expr, "8 ×");
        assert_eq!(c.clear_label(), "AC");
    }
}
