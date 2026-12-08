use super::{Compound, NbtTag};

/// Parse the compound form accepted by BTA's command reader.
pub fn parse_snbt_compound(input: &str) -> Option<Compound> {
    let mut reader = Reader { rest: input };
    let tag = reader.compound(0)?;
    reader.rest.is_empty().then_some(tag)
}

struct Reader<'a> {
    rest: &'a str,
}

impl Reader<'_> {
    fn peek(&self) -> Option<char> {
        self.rest.chars().next()
    }

    fn take(&mut self, ch: char) -> bool {
        if let Some(rest) = self.rest.strip_prefix(ch) {
            self.rest = rest;
            true
        } else {
            false
        }
    }

    fn skip_space(&mut self) {
        self.rest = self.rest.trim_start_matches(java_whitespace);
    }

    fn text(&mut self) -> Option<String> {
        if let Some(quote @ ('"' | '\'')) = self.peek() {
            self.take(quote);
            let mut text = String::new();
            let mut chars = self.rest.chars();
            while let Some(ch) = chars.next() {
                match ch {
                    ch if ch == quote => {
                        self.rest = chars.as_str();
                        return Some(text);
                    }
                    '\\' => {
                        let escaped = chars.next()?;
                        if escaped != quote && escaped != '\\' {
                            return None;
                        }
                        text.push(escaped);
                    }
                    ch => text.push(ch),
                }
            }
            return None;
        }
        let len = self
            .rest
            .find(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '+' | '.')))
            .unwrap_or(self.rest.len());
        let (text, rest) = self.rest.split_at(len);
        self.rest = rest;
        Some(text.to_owned())
    }

    fn compound(&mut self, depth: usize) -> Option<Compound> {
        if depth > 256 || !self.take('{') {
            return None;
        }
        let mut fields = Compound::new();
        self.skip_space();
        loop {
            if self.take('}') {
                return Some(fields);
            }
            let key = self.text()?;
            self.skip_space();
            if !self.take(':') {
                return None;
            }
            self.skip_space();
            fields.insert(key, self.value(depth + 1)?);
            self.skip_space();
            if !self.take(',') {
                return self.take('}').then_some(fields);
            }
            self.skip_space();
        }
    }

    fn value(&mut self, depth: usize) -> Option<NbtTag> {
        if depth > 256 {
            return None;
        }
        match self.peek()? {
            '{' => self.compound(depth).map(NbtTag::Compound),
            '[' => self.list(depth),
            _ => self.text().map(literal),
        }
    }

    fn list(&mut self, depth: usize) -> Option<NbtTag> {
        self.take('[');
        self.skip_space();
        match self.peek() {
            Some('B') => self
                .array('B', |text| {
                    suffixed_integer(text, 'b')?
                        .parse::<i8>()
                        .ok()
                        .map(|n| n as u8)
                })
                .map(NbtTag::ByteArray),
            Some('S') => self
                .array('S', |text| suffixed_integer(text, 's')?.parse::<i16>().ok())
                .map(NbtTag::ShortArray),
            Some('D') => self
                .array('D', |text| {
                    if let Some(scalar) =
                        strip_letter(text, 'd').filter(|s| valid_decimal(s, false))
                    {
                        scalar.parse::<f64>().ok()
                    } else if valid_decimal(text, true) {
                        text.parse::<f64>().ok()
                    } else {
                        None
                    }
                })
                .map(NbtTag::DoubleArray),
            _ => {
                let mut items = Vec::new();
                while self.peek().is_some_and(|ch| ch != ']') {
                    self.skip_space();
                    items.push(self.value(depth + 1)?);
                    self.skip_space();
                    if !self.take(',') {
                        break;
                    }
                }
                self.skip_space();
                let elem_tag = items.first().map_or(1, NbtTag::id);
                self.take(']').then_some(NbtTag::List { elem_tag, items })
            }
        }
    }

    fn array<T>(&mut self, prefix: char, parse: impl Fn(&str) -> Option<T>) -> Option<Vec<T>> {
        self.take(prefix);
        self.skip_space();
        if !self.take(';') {
            return None;
        }
        let mut values = Vec::new();
        while self.peek().is_some_and(|ch| ch != ']') {
            self.skip_space();
            values.push(parse(&self.text()?)?);
            self.skip_space();
            if !self.take(',') {
                break;
            }
        }
        self.skip_space();
        self.take(']').then_some(values)
    }
}

fn java_whitespace(ch: char) -> bool {
    ch.is_whitespace() && !matches!(ch, '\u{85}' | '\u{a0}' | '\u{2007}' | '\u{202f}')
        || matches!(ch, '\u{1c}'..='\u{1f}')
}

fn strip_letter(text: &str, letter: char) -> Option<&str> {
    text.strip_suffix([letter, letter.to_ascii_uppercase()])
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|ch| ch.is_ascii_digit())
}

fn valid_integer(text: &str) -> bool {
    let body = text.strip_prefix(['-', '+']).unwrap_or(text);
    body == "0" || !body.starts_with('0') && digits(body)
}

fn suffixed_integer(text: &str, suffix: char) -> Option<&str> {
    strip_letter(text, suffix).filter(|text| valid_integer(text))
}

fn valid_decimal(text: &str, require_point: bool) -> bool {
    let body = text.strip_prefix(['-', '+']).unwrap_or(text);
    let mantissa = if let Some((mantissa, exponent)) = body.split_once(['e', 'E']) {
        if !digits(exponent.strip_prefix(['-', '+']).unwrap_or(exponent)) {
            return false;
        }
        mantissa
    } else {
        body
    };
    if let Some((before, after)) = mantissa.split_once('.') {
        (before.is_empty() || digits(before))
            && (after.is_empty() || digits(after))
            && !(before.is_empty() && after.is_empty())
    } else {
        !require_point && digits(mantissa)
    }
}

fn literal(text: String) -> NbtTag {
    if text.eq_ignore_ascii_case("true") {
        return NbtTag::Byte(1);
    }
    if text.eq_ignore_ascii_case("false") {
        return NbtTag::Byte(0);
    }
    if let Some(value) = suffixed_integer(&text, 'b').and_then(|s| s.parse().ok()) {
        return NbtTag::Byte(value);
    }
    if let Some(value) = suffixed_integer(&text, 's').and_then(|s| s.parse().ok()) {
        return NbtTag::Short(value);
    }
    if valid_integer(&text)
        && let Ok(value) = text.parse()
    {
        return NbtTag::Int(value);
    }
    if let Some(value) = suffixed_integer(&text, 'l').and_then(|s| s.parse().ok()) {
        return NbtTag::Long(value);
    }
    if let Some(value) = strip_letter(&text, 'f')
        .filter(|s| valid_decimal(s, false))
        .and_then(|s| s.parse().ok())
    {
        return NbtTag::Float(value);
    }
    if let Some(value) = strip_letter(&text, 'd')
        .filter(|s| valid_decimal(s, false))
        .and_then(|s| s.parse().ok())
    {
        return NbtTag::Double(value);
    }
    if valid_decimal(&text, true)
        && let Ok(value) = text.parse()
    {
        return NbtTag::Double(value);
    }
    NbtTag::String(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_snbt_types_follow_the_pinned_literal_and_array_rules() {
        let fields = parse_snbt_compound(
            r#"{a:"123",b:'true',c:01,d:1e3,e:1.0e3,f:1e3f,g:128b,x:[B;1b,-2b],y:[S;3s],z:[D;1.5,2d],m:[1,2b]}"#,
        ).unwrap();
        assert_eq!(fields["a"], NbtTag::Int(123));
        assert_eq!(fields["b"], NbtTag::Byte(1));
        assert_eq!(fields["c"], NbtTag::String("01".into()));
        assert_eq!(fields["d"], NbtTag::String("1e3".into()));
        assert_eq!(fields["e"], NbtTag::Double(1000.));
        assert_eq!(fields["f"], NbtTag::Float(1000.));
        assert_eq!(fields["g"], NbtTag::String("128b".into()));
        assert_eq!(fields["x"], NbtTag::ByteArray(vec![1, 254]));
        assert_eq!(fields["y"], NbtTag::ShortArray(vec![3]));
        assert_eq!(fields["z"], NbtTag::DoubleArray(vec![1.5, 2.]));
        assert_eq!(
            fields["m"],
            NbtTag::List {
                elem_tag: 3,
                items: vec![NbtTag::Int(1), NbtTag::Byte(2)]
            }
        );
        assert!(parse_snbt_compound("{x:[B;]}").is_some());
        for bad in ["{x:[B]}", "{x:[L;1l]}", r#"{x:"a\q"}"#, "{x:1} extra"] {
            assert!(parse_snbt_compound(bad).is_none(), "{bad}");
        }
    }
}
