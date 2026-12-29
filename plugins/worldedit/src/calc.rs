//! `//calc`

use atomic_sdk::{Result, fail};

struct Reader<'a> {
    rest: &'a str,
    deep: u8,
}

impl Reader<'_> {
    fn eat(&mut self, c: char) -> bool {
        self.rest = self.rest.trim_start();
        match self.rest.strip_prefix(c) {
            Some(r) => {
                self.rest = r;
                true
            }
            None => false,
        }
    }

    fn sum(&mut self) -> Result<f64> {
        let mut v = self.product()?;
        loop {
            if self.eat('+') {
                v += self.product()?;
            } else if self.eat('-') {
                v -= self.product()?;
            } else {
                return Ok(v);
            }
        }
    }

    fn product(&mut self) -> Result<f64> {
        let mut v = self.sign()?;
        loop {
            if self.eat('*') {
                v *= self.sign()?;
            } else if self.eat('/') {
                v /= self.sign()?;
            } else if self.eat('%') {
                v %= self.sign()?;
            } else {
                return Ok(v);
            }
        }
    }

    fn sign(&mut self) -> Result<f64> {
        self.deep += 1;
        if self.deep > 100 {
            return fail("That is too deep");
        }
        let v = if self.eat('-') { -self.sign()? } else { self.power()? };
        self.deep -= 1;
        Ok(v)
    }

    fn power(&mut self) -> Result<f64> {
        let v = self.one()?;
        if self.eat('^') { Ok(v.powf(self.sign()?)) } else { Ok(v) }
    }

    fn one(&mut self) -> Result<f64> {
        if self.eat('(') {
            let v = self.sum()?;
            return if self.eat(')') { Ok(v) } else { fail("There is a ) missing") };
        }
        self.rest = self.rest.trim_start();
        let end = |rest: &str, f: fn(char) -> bool| rest.find(|c| !f(c)).unwrap_or(rest.len());
        let digits = end(self.rest, |c| c.is_ascii_digit() || c == '.');
        if digits > 0 {
            let (n, rest) = self.rest.split_at(digits);
            self.rest = rest;
            return n.parse().or_else(|_| fail(format!("{n} is no number")));
        }
        let (name, rest) = self.rest.split_at(end(self.rest, |c| c.is_ascii_alphanumeric()));
        self.rest = rest;
        match name {
            "pi" => return Ok(std::f64::consts::PI),
            "e" => return Ok(std::f64::consts::E),
            _ => {}
        }
        let f: fn(f64) -> f64 = match name {
            "sqrt" => f64::sqrt,
            "cbrt" => f64::cbrt,
            "abs" => f64::abs,
            "sin" => f64::sin,
            "cos" => f64::cos,
            "tan" => f64::tan,
            "asin" => f64::asin,
            "acos" => f64::acos,
            "atan" => f64::atan,
            "ln" | "log" => f64::ln,
            "log10" => f64::log10,
            "exp" => f64::exp,
            "floor" => f64::floor,
            "ceil" => f64::ceil,
            "round" => f64::round,
            "" => return fail("There is something missing"),
            _ => return fail(format!("There is no {name}")),
        };
        if !self.eat('(') {
            return fail(format!("{name} needs something in ( )"));
        }
        let v = self.sum()?;
        if self.eat(')') { Ok(f(v)) } else { fail("There is a ) missing") }
    }
}

pub fn calc(text: &str) -> Result<f64> {
    let mut r = Reader { rest: text, deep: 0 };
    let v = r.sum()?;
    if r.rest.trim().is_empty() { Ok(v) } else { fail(format!("What is {:?}?", r.rest.trim())) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_adds_up() {
        for (text, want) in
            [("1+2*3", 7.0), ("-(2^3)^2", -64.0), ("2^3^2", 512.0), ("sqrt(16) / 8 - 1", -0.5), ("7 % 4", 3.0)]
        {
            assert_eq!(super::calc(text).unwrap(), want, "{text}");
        }
        for text in ["", "1+", "(1", "foo(1)", "1 2"] {
            assert!(super::calc(text).is_err(), "{text}");
        }
    }
}
