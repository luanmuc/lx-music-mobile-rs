//! HTML 实体解码（对应原 `he.decode` 的常用子集）：命名实体、十进制/十六进制数字实体、单次解码。

fn named_entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{00A0}",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        "hellip" => "…",
        "ndash" => "–",
        "mdash" => "—",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "laquo" => "«",
        "raquo" => "»",
        "middot" => "·",
        "bull" => "•",
        "times" => "×",
        "divide" => "÷",
        "deg" => "°",
        "plusmn" => "±",
        "frac12" => "½",
        "frac14" => "¼",
        "frac34" => "¾",
        "sup1" => "¹",
        "sup2" => "²",
        "sup3" => "³",
        "micro" => "µ",
        "para" => "¶",
        "sect" => "§",
        "yen" => "¥",
        "euro" => "€",
        "pound" => "£",
        "cent" => "¢",
        "curren" => "¤",
        "brvbar" => "¦",
        "uml" => "¨",
        "ordf" => "ª",
        "ordm" => "º",
        "not" => "¬",
        "shy" => "\u{00AD}",
        "macr" => "¯",
        "acute" => "´",
        "cedil" => "¸",
        "iquest" => "¿",
        "iexcl" => "¡",
        "szlig" => "ß",
        "aelig" => "æ",
        "AElig" => "Æ",
        "oslash" => "ø",
        "Oslash" => "Ø",
        "aring" => "å",
        "Aring" => "Å",
        "ccedil" => "ç",
        "Ccedil" => "Ç",
        "ntilde" => "ñ",
        "Ntilde" => "Ñ",
        "eacute" => "é",
        "egrave" => "è",
        "ecirc" => "ê",
        "euml" => "ë",
        "aacute" => "á",
        "agrave" => "à",
        "acirc" => "â",
        "auml" => "ä",
        "oacute" => "ó",
        "ograve" => "ò",
        "ocirc" => "ô",
        "ouml" => "ö",
        "uacute" => "ú",
        "ugrave" => "ù",
        "ucirc" => "û",
        "uuml" => "ü",
        "iacute" => "í",
        "igrave" => "ì",
        "icirc" => "î",
        "iuml" => "ï",
        "yacute" => "ý",
        "yuml" => "ÿ",
        _ => return None,
    })
}

fn decode_numeric_code(code: u32) -> Option<char> {
    if code == 0 || code > 0x10FFFF || (0xD800..=0xDFFF).contains(&code) {
        return Some('\u{FFFD}');
    }
    // HTML5 数字引用对 0x80–0x9F 做 Windows-1252 映射。
    let mapped = match code {
        0x80 => Some('€'),
        0x82 => Some('‚'),
        0x83 => Some('ƒ'),
        0x84 => Some('„'),
        0x85 => Some('…'),
        0x86 => Some('†'),
        0x87 => Some('‡'),
        0x88 => Some('ˆ'),
        0x89 => Some('‰'),
        0x8A => Some('Š'),
        0x8B => Some('‹'),
        0x8C => Some('Œ'),
        0x8E => Some('Ž'),
        0x91 => Some('‘'),
        0x92 => Some('’'),
        0x93 => Some('“'),
        0x94 => Some('”'),
        0x95 => Some('•'),
        0x96 => Some('–'),
        0x97 => Some('—'),
        0x98 => Some('˜'),
        0x99 => Some('™'),
        0x9A => Some('š'),
        0x9B => Some('›'),
        0x9C => Some('œ'),
        0x9E => Some('ž'),
        0x9F => Some('Ÿ'),
        _ => None,
    };
    mapped.or_else(|| char::from_u32(code))
}

pub fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let Some(semi_rel) = after.find(';') else {
            out.push('&');
            rest = after;
            continue;
        };
        if semi_rel > 32 {
            out.push('&');
            rest = after;
            continue;
        }
        let entity = &after[..semi_rel];
        let replacement: Option<String> = if let Some(hex) = entity
            .strip_prefix("#x")
            .or_else(|| entity.strip_prefix("#X"))
        {
            u32::from_str_radix(hex, 16)
                .ok()
                .and_then(decode_numeric_code)
                .map(|c| c.to_string())
        } else if let Some(dec) = entity.strip_prefix('#') {
            dec.parse::<u32>()
                .ok()
                .and_then(decode_numeric_code)
                .map(|c| c.to_string())
        } else {
            named_entity(entity).map(str::to_string)
        };
        match replacement {
            Some(text) => {
                out.push_str(&text);
                rest = &after[semi_rel + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_named_and_numeric_entities() {
        assert_eq!(
            decode_html_entities("A &amp; B &lt;C&gt; &quot;x&quot; &#39;y&#x27;"),
            "A & B <C> \"x\" 'y'"
        );
        assert_eq!(decode_html_entities("晴天&#8239;&#8211;Live"), "晴天\u{202F}–Live");
        assert_eq!(decode_html_entities("Tom &amp; Jerry &unknown; &copy;"), "Tom & Jerry &unknown; ©");
        assert_eq!(decode_html_entities("&#x1F600; &#0;"), "😀 \u{FFFD}");
        assert_eq!(decode_html_entities("&amp;lt;"), "&lt;");
        assert_eq!(decode_html_entities("plain"), "plain");
    }
}