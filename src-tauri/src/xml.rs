//! Shared XML/HTML text helpers: entity decoding and XML attribute lookup.
//!
//! XML knows only its five predefined entities, while HTML, Office and EPUB
//! text additionally use common named HTML entities. Both formats share the
//! same numeric character reference rules.

use regex::Regex;

const XML_NAMED: &[(&str, char)] = &[
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
];

const HTML_NAMED: &[(&str, char)] = &[
    ("nbsp", ' '),
    ("ensp", ' '),
    ("emsp", ' '),
    ("thinsp", ' '),
    ("ndash", '–'),
    ("mdash", '—'),
    ("hellip", '…'),
    ("lsquo", '‘'),
    ("rsquo", '’'),
    ("sbquo", '‚'),
    ("ldquo", '“'),
    ("rdquo", '”'),
    ("bdquo", '„'),
    ("laquo", '«'),
    ("raquo", '»'),
    ("lsaquo", '‹'),
    ("rsaquo", '›'),
    ("bull", '•'),
    ("middot", '·'),
    ("trade", '™'),
    ("copy", '©'),
    ("reg", '®'),
    ("deg", '°'),
    ("plusmn", '±'),
    ("times", '×'),
    ("divide", '÷'),
    ("frac12", '½'),
    ("frac14", '¼'),
    ("frac34", '¾'),
    ("sup1", '¹'),
    ("sup2", '²'),
    ("sup3", '³'),
    ("micro", 'µ'),
    ("para", '¶'),
    ("sect", '§'),
    ("euro", '€'),
    ("pound", '£'),
    ("yen", '¥'),
    ("cent", '¢'),
    ("curren", '¤'),
    ("iexcl", '¡'),
    ("iquest", '¿'),
    ("brvbar", '¦'),
    ("uml", '¨'),
    ("macr", '¯'),
    ("acute", '´'),
    ("cedil", '¸'),
    ("ordf", 'ª'),
    ("ordm", 'º'),
    ("not", '¬'),
    ("shy", '\u{00AD}'),
    ("auml", 'ä'),
    ("ouml", 'ö'),
    ("uuml", 'ü'),
    ("Auml", 'Ä'),
    ("Ouml", 'Ö'),
    ("Uuml", 'Ü'),
    ("szlig", 'ß'),
    ("agrave", 'à'),
    ("aacute", 'á'),
    ("acirc", 'â'),
    ("atilde", 'ã'),
    ("aring", 'å'),
    ("aelig", 'æ'),
    ("ccedil", 'ç'),
    ("egrave", 'è'),
    ("eacute", 'é'),
    ("ecirc", 'ê'),
    ("euml", 'ë'),
    ("igrave", 'ì'),
    ("iacute", 'í'),
    ("icirc", 'î'),
    ("iuml", 'ï'),
    ("eth", 'ð'),
    ("ntilde", 'ñ'),
    ("ograve", 'ò'),
    ("oacute", 'ó'),
    ("ocirc", 'ô'),
    ("otilde", 'õ'),
    ("oslash", 'ø'),
    ("ugrave", 'ù'),
    ("uacute", 'ú'),
    ("ucirc", 'û'),
    ("yacute", 'ý'),
    ("thorn", 'þ'),
    ("yuml", 'ÿ'),
    ("Agrave", 'À'),
    ("Aacute", 'Á'),
    ("Acirc", 'Â'),
    ("Atilde", 'Ã'),
    ("Aring", 'Å'),
    ("AElig", 'Æ'),
    ("Ccedil", 'Ç'),
    ("Egrave", 'È'),
    ("Eacute", 'É'),
    ("Ecirc", 'Ê'),
    ("Euml", 'Ë'),
    ("Igrave", 'Ì'),
    ("Iacute", 'Í'),
    ("Icirc", 'Î'),
    ("Iuml", 'Ï'),
    ("ETH", 'Ð'),
    ("Ntilde", 'Ñ'),
    ("Ograve", 'Ò'),
    ("Oacute", 'Ó'),
    ("Ocirc", 'Ô'),
    ("Otilde", 'Õ'),
    ("Oslash", 'Ø'),
    ("Ugrave", 'Ù'),
    ("Uacute", 'Ú'),
    ("Ucirc", 'Û'),
    ("Yacute", 'Ý'),
    ("THORN", 'Þ'),
    ("alpha", 'α'),
    ("beta", 'β'),
    ("gamma", 'γ'),
    ("delta", 'δ'),
    ("epsilon", 'ε'),
    ("zeta", 'ζ'),
    ("eta", 'η'),
    ("theta", 'θ'),
    ("iota", 'ι'),
    ("kappa", 'κ'),
    ("lambda", 'λ'),
    ("mu", 'μ'),
    ("nu", 'ν'),
    ("xi", 'ξ'),
    ("omicron", 'ο'),
    ("pi", 'π'),
    ("rho", 'ρ'),
    ("sigma", 'σ'),
    ("tau", 'τ'),
    ("upsilon", 'υ'),
    ("phi", 'φ'),
    ("chi", 'χ'),
    ("psi", 'ψ'),
    ("omega", 'ω'),
    ("larr", '←'),
    ("rarr", '→'),
    ("uarr", '↑'),
    ("darr", '↓'),
    ("harr", '↔'),
    ("minus", '−'),
    ("lowast", '∗'),
    ("ne", '≠'),
    ("le", '≤'),
    ("ge", '≥'),
    ("infin", '∞'),
    ("asymp", '≈'),
    ("equiv", '≡'),
    ("sum", '∑'),
    ("prod", '∏'),
    ("radic", '√'),
    ("part", '∂'),
    ("nabla", '∇'),
    ("isin", '∈'),
    ("notin", '∉'),
    ("cup", '∪'),
    ("cap", '∩'),
    ("empty", '∅'),
    ("forall", '∀'),
    ("exist", '∃'),
    ("and", '∧'),
    ("or", '∨'),
    ("int", '∫'),
    ("there4", '∴'),
    ("sim", '∼'),
    ("cong", '≅'),
    ("prop", '∝'),
    ("Dcaron", 'Ď'),
    ("dcaron", 'ď'),
    ("Ccaron", 'Č'),
    ("ccaron", 'č'),
    ("Ecaron", 'Ě'),
    ("ecaron", 'ě'),
    ("Ncaron", 'Ň'),
    ("ncaron", 'ň'),
    ("Rcaron", 'Ř'),
    ("rcaron", 'ř'),
    ("Scaron", 'Š'),
    ("scaron", 'š'),
    ("Tcaron", 'Ť'),
    ("tcaron", 'ť'),
    ("Uring", 'Ů'),
    ("uring", 'ů'),
    ("Zcaron", 'Ž'),
    ("zcaron", 'ž'),
];

/// Longest valid entity is short (`#x10FFFF` has 8 characters). Bounding the
/// look-ahead keeps malformed `&` runs linear instead of O(n²).
const MAX_ENTITY_LEN: usize = 32;

pub(crate) fn decode_xml(raw: &str) -> String {
    decode(raw, false)
}

pub(crate) fn decode_html(raw: &str) -> String {
    decode(raw, true)
}

fn decode(raw: &str, html: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(index) = rest.find('&') {
        out.push_str(&rest[..index]);
        let after = &rest[index + 1..];
        let window = &after[..after.len().min(MAX_ENTITY_LEN + 1)];
        if let Some(end) = window.find(';') {
            let entity = &after[..end];
            if !entity.contains('&') {
                if let Some(decoded) = decode_entity(entity, html) {
                    out.push(decoded);
                    rest = &after[end + 1..];
                    continue;
                }
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn decode_entity(entity: &str, html: bool) -> Option<char> {
    if let Some(hex) = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
    {
        if hex.is_empty() || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        return u32::from_str_radix(hex, 16)
            .ok()
            .filter(|point| *point > 0)
            .and_then(char::from_u32);
    }
    if let Some(decimal) = entity.strip_prefix('#') {
        if decimal.is_empty() || !decimal.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        return decimal
            .parse::<u32>()
            .ok()
            .filter(|point| *point > 0)
            .and_then(char::from_u32);
    }
    let lookup = |table: &[(&str, char)]| {
        table
            .iter()
            .find(|(name, _)| *name == entity)
            .map(|(_, value)| *value)
    };
    lookup(XML_NAMED).or_else(|| if html { lookup(HTML_NAMED) } else { None })
}

pub(crate) fn xml_attribute(attrs: &str, name: &str) -> Option<String> {
    let pattern = format!(r#"\b{}=\"([^\"]*)\""#, regex::escape(name));
    Regex::new(&pattern)
        .ok()
        .and_then(|regex| regex.captures(attrs))
        .map(|caps| caps[1].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_xml_entities() {
        assert_eq!(
            decode_xml("<&lt;&gt;&quot;&apos;&amp; &#65;&#x42; &nbsp; &#0; &#xD800; &#xZZ; &#x+41; &amp"),
            "<<>\"'& AB &nbsp; &#0; &#xD800; &#xZZ; &#x+41; &amp"
        );
        assert_eq!(decode_xml("&&amp; &amp&;"), "&& &amp&;");
    }

    #[test]
    fn decodes_html_entities() {
        assert_eq!(
            decode_html("A&nbsp;B &ndash; &mdash; &hellip; &copy; &reg; &euro; &auml;&ouml;&uuml;&Auml;&Ouml;&Uuml;&szlig; &#x42; &#x1F600; &bogus; &amp"),
            "A B – — … © ® € äöüÄÖÜß B 😀 &bogus; &amp"
        );
        assert_eq!(decode_html("&&amp; &amp&; &; &x;"), "&& &amp&; &; &x;");
    }

    #[test]
    fn keeps_long_malformed_ampersand_runs_linear() {
        let input = format!("{}&x;", "&".repeat(20_000));
        let output = decode_html(&input);
        assert_eq!(output.len(), input.len());
        assert!(output.ends_with("&x;"));
    }
}
