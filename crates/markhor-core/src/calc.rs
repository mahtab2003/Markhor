// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared arithmetic expression engine (v0.0.8: extracted from
//! markhor-search's Moonlight calculator so Moonlight and markhor-calculator
//! evaluate identically).
//!
//! Grammar: numbers, + - * / % ^ (right-associative), parentheses,
//! unary minus, the constants pi/e, and the single-argument
//! functions sqrt, sin, cos, tan, asin, acos, atan, log (base 10),
//! ln, abs, exp. Returns None for malformed input or non-finite
//! results (division by zero included).

pub fn calculate(expr: &str) -> Option<f64> {
    let expr = expr.trim();
    if expr.is_empty() {
        return None;
    }
    if !expr
        .chars()
        .all(|c| c.is_ascii_digit() || c.is_ascii_alphabetic() || "+-*/%^(). ".contains(c))
    {
        return None;
    }
    // R21: pasted input is unbounded; deep nesting
    // ("((((…", "----…1", "1^1^1…") recursed until the
    // stack overflowed and killed Moonlight/Calculator.
    if expr.len() > 4096 {
        return None;
    }
    let mut p = Parser {
        chars: expr.chars().collect(),
        pos: 0,
        depth: 0,
    };
    let v = p.expr()?;
    p.skip_ws();
    if p.pos != p.chars.len() || !v.is_finite() {
        return None;
    }
    Some(v)
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn skip_ws(&mut self) {
        while self.pos < self.chars.len() && self.chars[self.pos] == ' ' {
            self.pos += 1;
        }
    }
    fn peek(&mut self) -> Option<char> {
        self.skip_ws();
        self.chars.get(self.pos).copied()
    }
    fn expr(&mut self) -> Option<f64> {
        let mut v = self.term()?;
        loop {
            match self.peek() {
                Some('+') => {
                    self.pos += 1;
                    v += self.term()?;
                }
                Some('-') => {
                    self.pos += 1;
                    v -= self.term()?;
                }
                _ => return Some(v),
            }
        }
    }
    fn term(&mut self) -> Option<f64> {
        let mut v = self.factor()?;
        loop {
            match self.peek() {
                Some('*') => {
                    self.pos += 1;
                    v *= self.factor()?;
                }
                Some('/') => {
                    self.pos += 1;
                    let d = self.factor()?;
                    if d == 0.0 {
                        return None;
                    }
                    v /= d;
                }
                Some('%') => {
                    self.pos += 1;
                    let d = self.factor()?;
                    if d == 0.0 {
                        return None;
                    }
                    v %= d;
                }
                _ => return Some(v),
            }
        }
    }
    fn factor(&mut self) -> Option<f64> {
        let base = self.unary()?;
        if self.peek() == Some('^') {
            self.pos += 1;
            self.depth += 1;
            if self.depth > 64 { return None; }
            let exp = self.factor()?;
            self.depth -= 1;
            Some(base.powf(exp))
        } else {
            Some(base)
        }
    }
    fn unary(&mut self) -> Option<f64> {
        if self.peek() == Some('-') {
            self.pos += 1;
            self.depth += 1;
            if self.depth > 64 { return None; }
            let v = self.unary()?;
            self.depth -= 1;
            return Some(-v);
        }
        if self.peek() == Some('(') {
            self.pos += 1;
            self.depth += 1;
            if self.depth > 64 { return None; }
            let v = self.expr()?;
            self.depth -= 1;
            if self.peek() != Some(')') {
                return None;
            }
            self.pos += 1;
            return Some(v);
        }
        // Identifier: constant or function call.
        self.skip_ws();
        if self.pos < self.chars.len() && self.chars[self.pos].is_ascii_alphabetic() {
            let start = self.pos;
            while self.pos < self.chars.len() && self.chars[self.pos].is_ascii_alphabetic() {
                self.pos += 1;
            }
            let name: String = self.chars[start..self.pos].iter().collect();
            match name.as_str() {
                "pi" => return Some(std::f64::consts::PI),
                "e" => return Some(std::f64::consts::E),
                "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "log" | "ln" | "abs" | "exp" => {
                    if self.peek() != Some('(') {
                        return None;
                    }
                    self.pos += 1;
                    self.depth += 1;
                    if self.depth > 64 { return None; }
                    let arg = self.expr()?;
                    self.depth -= 1;
                    if self.peek() != Some(')') {
                        return None;
                    }
                    self.pos += 1;
                    let v = match name.as_str() {
                        "sqrt" => {
                            if arg < 0.0 {
                                return None;
                            }
                            arg.sqrt()
                        }
                        "sin" => arg.sin(),
                        "cos" => arg.cos(),
                        "tan" => arg.tan(),
                        "asin" => arg.asin(),
                        "acos" => arg.acos(),
                        "atan" => arg.atan(),
                        "log" => {
                            if arg <= 0.0 {
                                return None;
                            }
                            arg.log10()
                        }
                        "ln" => {
                            if arg <= 0.0 {
                                return None;
                            }
                            arg.ln()
                        }
                        "abs" => arg.abs(),
                        "exp" => arg.exp(),
                        _ => unreachable!(),
                    };
                    return if v.is_finite() { Some(v) } else { None };
                }
                _ => return None,
            }
        }
        // Number.
        let start = self.pos;
        let mut seen_dot = false;
        while self.pos < self.chars.len() {
            let c = self.chars[self.pos];
            if c.is_ascii_digit() {
                self.pos += 1;
            } else if c == '.' && !seen_dot {
                seen_dot = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if start == self.pos {
            return None;
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        text.parse::<f64>().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic() {
        assert_eq!(calculate("2+3*4"), Some(14.0));
        assert_eq!(calculate("(2+3)*4"), Some(20.0));
        assert_eq!(calculate("2^10"), Some(1024.0));
        assert_eq!(calculate("-5+3"), Some(-2.0));
        assert_eq!(calculate("10/4"), Some(2.5));
        assert_eq!(calculate("10%3"), Some(1.0));
        assert_eq!(calculate("5"), Some(5.0));
        assert_eq!(calculate("1/0"), None);
        assert_eq!(calculate("2+"), None);
        assert_eq!(calculate("hello"), None);
        assert_eq!(calculate(""), None);
    }

    #[test]
    fn deep_nesting_refused_not_stack_overflow() {
        assert_eq!(calculate(&"(".repeat(5000)), None);
        assert_eq!(calculate(&format!("{}1", "-".repeat(500))), None);
        assert_eq!(calculate(&format!("1{}", "^1".repeat(500))), None);
        assert_eq!(calculate(&format!("{}1{}", "(".repeat(20), ")".repeat(20))), Some(1.0));
    }

    #[test]
    fn functions_and_constants() {
        assert_eq!(calculate("sqrt(16)"), Some(4.0));
        assert_eq!(calculate("sqrt(-1)"), None);
        assert!((calculate("pi").unwrap() - std::f64::consts::PI).abs() < 1e-12);
        assert!((calculate("sin(pi/2)").unwrap() - 1.0).abs() < 1e-9);
        assert!((calculate("log(1000)").unwrap() - 3.0).abs() < 1e-9);
        assert_eq!(calculate("abs(-7)"), Some(7.0));
        assert_eq!(calculate("2*sqrt(9)+1"), Some(7.0));
    }
}
