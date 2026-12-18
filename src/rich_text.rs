#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpanStyle {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RichSpan {
    pub text: String,
    pub style: SpanStyle,
}

const MAX_DEPTH: usize = 16;

/// Parse one line of inline rich-label markup into styled spans.
pub fn parse_rich_line(line: &str) -> Vec<RichSpan> {
    let mut spans = Vec::new();
    parse_into(line, SpanStyle::default(), 0, &mut spans);
    spans
}

/// Remove inline rich-label markup while preserving line breaks verbatim.
pub fn strip_rich_markup(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            parse_rich_line(line)
                .into_iter()
                .map(|span| span.text)
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether any line contains rich-label markup or escapes that change its text.
pub fn has_rich_markup(text: &str) -> bool {
    text.split('\n').any(|line| {
        let spans = parse_rich_line(line);
        if spans
            .iter()
            .any(|span| span.style.bold || span.style.italic || span.style.code)
        {
            return true;
        }
        let stripped = spans
            .iter()
            .map(|span| span.text.as_str())
            .collect::<String>();
        stripped != line
    })
}

fn parse_into(input: &str, base: SpanStyle, depth: usize, out: &mut Vec<RichSpan>) {
    if input.is_empty() {
        return;
    }
    if depth >= MAX_DEPTH {
        push_span(out, input, base);
        return;
    }
    let bytes = input.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' {
            if let Some(&next) = bytes.get(index + 1)
                && matches!(next, b'*' | b'`' | b'\\')
            {
                push_span(out, &input[index + 1..index + 2], base);
                index += 2;
                continue;
            }
            push_span(out, "\\", base);
            index += 1;
            continue;
        }
        if bytes[index] == b'`' {
            if let Some(relative) = input[index + 1..].find('`')
                && relative > 0
            {
                let end = index + 1 + relative;
                let mut style = base;
                style.code = true;
                push_span(out, &input[index + 1..end], style);
                index = end + 1;
                continue;
            }
            push_span(out, "`", base);
            index += 1;
            continue;
        }
        if bytes[index] == b'*' {
            if input[index..].starts_with("***") {
                if starts_with_content(input, index + 3)
                    && let Some(end) = find_closing(input, index + 3, "***", false)
                {
                    let mut style = base;
                    style.bold = true;
                    style.italic = true;
                    parse_into(&input[index + 3..end], style, depth + 1, out);
                    index = end + 3;
                    continue;
                }
                push_span(out, "***", base);
                index += 3;
                continue;
            }
            if input[index..].starts_with("**") {
                if starts_with_content(input, index + 2)
                    && let Some(end) = find_closing(input, index + 2, "**", false)
                {
                    let mut style = base;
                    style.bold = true;
                    parse_into(&input[index + 2..end], style, depth + 1, out);
                    index = end + 2;
                    continue;
                }
                push_span(out, "**", base);
                index += 2;
                continue;
            }
            if !preceded_by_dots(input, index)
                && starts_with_content(input, index + 1)
                && let Some(end) = find_closing(input, index + 1, "*", true)
            {
                let mut style = base;
                style.italic = true;
                parse_into(&input[index + 1..end], style, depth + 1, out);
                index = end + 1;
                continue;
            }
            push_span(out, "*", base);
            index += 1;
            continue;
        }
        let Some(ch) = input[index..].chars().next() else {
            break;
        };
        let next = index + ch.len_utf8();
        push_span(out, &input[index..next], base);
        index = next;
    }
}

fn starts_with_content(input: &str, index: usize) -> bool {
    input
        .get(index..)
        .and_then(|rest| rest.chars().next())
        .is_some_and(|ch| !ch.is_ascii_whitespace())
}

fn preceded_by_dots(input: &str, index: usize) -> bool {
    index >= 2 && input.as_bytes()[index - 2..index] == *b".."
}

fn find_closing(input: &str, from: usize, marker: &str, italic: bool) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut index = from;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' if matches!(bytes.get(index + 1), Some(b'*' | b'`' | b'\\')) => {
                index += 2;
                continue;
            }
            b'`' if marker != "`" => {
                if let Some(relative) = input[index + 1..].find('`')
                    && relative > 0
                {
                    index += relative + 2;
                    continue;
                }
                index += 1;
                continue;
            }
            _ => {}
        }
        if input[index..].starts_with(marker) {
            let preceded_by_non_space = input[..index]
                .chars()
                .next_back()
                .is_some_and(|ch| !ch.is_ascii_whitespace());
            if italic {
                let next_star = bytes.get(index + 1) == Some(&b'*');
                let prev_star = index > 0 && bytes[index - 1] == b'*';
                let prev_dots = index >= 2 && bytes[index - 2..index] == *b"..";
                if preceded_by_non_space && !next_star && !prev_star && !prev_dots {
                    return Some(index);
                }
            } else if preceded_by_non_space {
                return Some(index);
            }
        }
        let Some(ch) = input[index..].chars().next() else {
            break;
        };
        index += ch.len_utf8();
    }
    None
}

fn push_span(out: &mut Vec<RichSpan>, text: &str, style: SpanStyle) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut()
        && last.style == style
    {
        last.text.push_str(text);
        return;
    }
    out.push(RichSpan {
        text: text.to_string(),
        style,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str, bold: bool, italic: bool, code: bool) -> RichSpan {
        RichSpan {
            text: text.to_string(),
            style: SpanStyle { bold, italic, code },
        }
    }

    #[test]
    fn plain_text_is_a_single_unstyled_span() {
        let spans = parse_rich_line("Payment Service");
        assert_eq!(spans, vec![span("Payment Service", false, false, false)]);
        assert!(!has_rich_markup("Payment Service"));
        assert!(parse_rich_line("").is_empty());
        assert!(!has_rich_markup(""));
        assert_eq!(strip_rich_markup("Payment Service"), "Payment Service");
    }

    #[test]
    fn basic_emphasis_and_code_styles() {
        assert_eq!(
            parse_rich_line("**bold**"),
            vec![span("bold", true, false, false)]
        );
        assert_eq!(
            parse_rich_line("*italic*"),
            vec![span("italic", false, true, false)]
        );
        assert_eq!(
            parse_rich_line("`code`"),
            vec![span("code", false, false, true)]
        );
        assert_eq!(
            parse_rich_line("***both***"),
            vec![span("both", true, true, false)]
        );
        assert!(has_rich_markup("**bold**"));
        assert!(has_rich_markup("*italic*"));
        assert!(has_rich_markup("`code`"));
        assert_eq!(
            strip_rich_markup("**bold** *italic* `code`"),
            "bold italic code"
        );
    }

    #[test]
    fn mixed_sentence_and_nested_styles() {
        let line = "Calls **Payments** via `POST /orders` (*async*)";
        assert_eq!(
            parse_rich_line(line),
            vec![
                span("Calls ", false, false, false),
                span("Payments", true, false, false),
                span(" via ", false, false, false),
                span("POST /orders", false, false, true),
                span(" (", false, false, false),
                span("async", false, true, false),
                span(")", false, false, false),
            ]
        );
        assert_eq!(
            strip_rich_markup(line),
            "Calls Payments via POST /orders (async)"
        );

        assert_eq!(
            parse_rich_line("**bold *italic* `code`**"),
            vec![
                span("bold ", true, false, false),
                span("italic", true, true, false),
                span(" ", true, false, false),
                span("code", true, false, true),
            ]
        );
        assert_eq!(
            parse_rich_line("*italic with `code` inside*"),
            vec![
                span("italic with ", false, true, false),
                span("code", false, true, true),
                span(" inside", false, true, false),
            ]
        );
        assert_eq!(
            parse_rich_line("`**not bold** *not italic* \\x`"),
            vec![span("**not bold** *not italic* \\x", false, false, true)]
        );
    }

    #[test]
    fn unmatched_delimiters_stay_literal() {
        for line in ["**open", "*open", "`open", "***open", "**open*"] {
            let spans = parse_rich_line(line);
            assert_eq!(
                spans
                    .iter()
                    .map(|span| span.text.as_str())
                    .collect::<String>(),
                line
            );
            assert!(
                spans.iter().all(|span| span.style == SpanStyle::default()),
                "unexpected style for {line:?}: {spans:?}"
            );
            assert!(!has_rich_markup(line), "unexpected markup for {line:?}");
        }
    }

    #[test]
    fn engineering_syntax_remains_literal() {
        for line in [
            "0..*",
            "1..*",
            "0..* to 1..*",
            "0..* -> 1..*",
            "a * b",
            "2 * 3 * 4",
            r"C:\Users\app",
            r"\n",
        ] {
            let spans = parse_rich_line(line);
            assert_eq!(
                spans
                    .iter()
                    .map(|span| span.text.as_str())
                    .collect::<String>(),
                line,
                "text changed for {line:?}"
            );
            assert!(
                spans.iter().all(|span| span.style == SpanStyle::default()),
                "unexpected style for {line:?}: {spans:?}"
            );
            assert!(!has_rich_markup(line), "unexpected markup for {line:?}");
        }
    }

    #[test]
    fn escapes_emit_literal_characters() {
        assert_eq!(
            parse_rich_line(r"\*literal\*"),
            vec![span("*literal*", false, false, false)]
        );
        assert_eq!(
            parse_rich_line(r"\`code\`"),
            vec![span("`code`", false, false, false)]
        );
        assert_eq!(
            parse_rich_line(r"back\\slash"),
            vec![span("back\\slash", false, false, false)]
        );
        assert_eq!(
            parse_rich_line(r"**bold \* still bold**"),
            vec![span("bold * still bold", true, false, false)]
        );
        assert!(has_rich_markup(r"\*literal\*"));
        assert_eq!(strip_rich_markup(r"\*literal\*"), "*literal*");
        assert!(!has_rich_markup(r"C:\Users\app"));
    }

    #[test]
    fn multiline_strip_preserves_blank_lines_and_unicode() {
        let text = "**Hello**\n\n*world* `x`\n😀 e\u{301}\n";
        assert_eq!(strip_rich_markup(text), "Hello\n\nworld x\n😀 e\u{301}\n");
        assert!(has_rich_markup(text));
        assert!(!has_rich_markup("plain\n\n😀 e\u{301}\n"));
        assert_eq!(
            parse_rich_line("**café** *naïve* `東京`"),
            vec![
                span("café", true, false, false),
                span(" ", false, false, false),
                span("naïve", false, true, false),
                span(" ", false, false, false),
                span("東京", false, false, true),
            ]
        );
        assert_eq!(
            parse_rich_line("👨‍👩‍👧‍👦 **ok**"),
            vec![
                span("👨‍👩‍👧‍👦 ", false, false, false),
                span("ok", true, false, false),
            ]
        );
    }

    #[test]
    fn malformed_and_adversarial_inputs_never_panic() {
        let cases = [
            "*",
            "**",
            "***",
            "`",
            "\\",
            "****",
            "* *",
            "*** ***",
            "** *x* **",
            "```",
            "````",
            "a**b**c",
            "***a**",
            "\u{301}*x*",
            &"**".repeat(64),
            &"*a".repeat(64),
            &"`".repeat(64),
        ];
        for case in cases {
            let spans = parse_rich_line(case);
            let _ = spans
                .iter()
                .map(|span| span.text.as_str())
                .collect::<String>();
            let _ = has_rich_markup(case);
            let _ = strip_rich_markup(case);
        }
        assert!(
            parse_rich_line("\u{301}*x*")
                .iter()
                .any(|span| span.text == "x")
        );
    }
}
