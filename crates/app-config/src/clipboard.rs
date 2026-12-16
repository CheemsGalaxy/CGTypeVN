use core::ptr;

use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};

use crate::to_wide_null;

const CF_UNICODETEXT: u32 = 13;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardAction {
    LegacyToUnicode,
    ToggleCase,
}

// chỉ đọc/ghi clipboard khi người dùng chủ động gọi hotkey chuyển mã, không chạm khi gõ bình thường
pub fn convert_clipboard_preserving_rich_text(action: ClipboardAction) -> bool {
    let transform: fn(&str) -> String = match action {
        ClipboardAction::LegacyToUnicode => convert_legacy_vietnamese_to_unicode,
        ClipboardAction::ToggleCase => toggle_vietnamese_case,
    };

    let cf_html = register_format("HTML Format");
    let cf_rtf = register_format("Rich Text Format");

    unsafe {
        if OpenClipboard(ptr::null_mut()) == 0 {
            return false;
        }

        let plain = read_unicode_clipboard();
        let html = if cf_html != 0 {
            read_bytes_clipboard(cf_html).and_then(|bytes| String::from_utf8(bytes).ok())
        } else {
            None
        };
        let rtf = if cf_rtf != 0 {
            read_bytes_clipboard(cf_rtf).and_then(|bytes| String::from_utf8(bytes).ok())
        } else {
            None
        };

        if plain.is_none() && html.is_none() && rtf.is_none() {
            CloseClipboard();
            return false;
        }

        let new_plain = plain.as_deref().map(transform);
        let new_html = html.as_deref().map(|h| transform_cf_html(h, transform));
        let new_rtf = rtf.as_deref().map(|r| transform_rtf(r, transform));

        EmptyClipboard();
        if let Some(ref p) = new_plain {
            write_unicode_clipboard(p);
        }
        if let Some(ref h) = new_html {
            write_bytes_clipboard(cf_html, h.as_bytes());
        }
        if let Some(ref r) = new_rtf {
            write_bytes_clipboard(cf_rtf, r.as_bytes());
        }
        CloseClipboard();
        true
    }
}

pub fn toggle_vietnamese_case(input: &str) -> String {
    let mut upper_count = 0usize;
    let mut lower_count = 0usize;
    for ch in input.chars() {
        if ch.is_uppercase() {
            upper_count += 1;
        } else if ch.is_lowercase() {
            lower_count += 1;
        }
    }
    if upper_count > lower_count {
        input.to_lowercase()
    } else {
        input.to_uppercase()
    }
}

// nhận diện và chuyển đổi các chuỗi mã tcvn3 (abc) hoặc vni-windows sang unicode dựng sẵn
pub fn convert_legacy_vietnamese_to_unicode(input: &str) -> String {
    if looks_like_vni_windows(input) {
        return vni_windows_to_unicode(input);
    }
    tcvn3_to_unicode(input)
}

fn looks_like_vni_windows(text: &str) -> bool {
    let mut prev: Option<char> = None;
    for ch in text.chars() {
        if let Some(p) = prev
            && combine_vni_pair(p, ch).is_some()
        {
            return true;
        }
        prev = Some(ch);
    }
    false
}

fn tcvn3_char(ch: char) -> char {
    match ch as u32 {
        0x00A1 => 'Ă',
        0x00A2 => 'Â',
        0x00A3 => 'Ê',
        0x00A4 => 'Ô',
        0x00A5 => 'Ơ',
        0x00A6 => 'Ư',
        0x00A7 => 'Đ',
        0x00A8 => 'ă',
        0x00A9 => 'â',
        0x00AA => 'ê',
        0x00AB => 'ô',
        0x00AC => 'ơ',
        0x00AD => 'ư',
        0x00AE => 'đ',
        0x00B5 => 'à',
        0x00B6 => 'ả',
        0x00B7 => 'ã',
        0x00B8 => 'á',
        0x00B9 => 'ạ',
        0x00BB => 'ằ',
        0x00BC => 'ẳ',
        0x00BD => 'ẵ',
        0x00BE => 'ắ',
        0x00C6 => 'ặ',
        0x00C7 => 'ầ',
        0x00C8 => 'ẩ',
        0x00C9 => 'ẫ',
        0x00CA => 'ấ',
        0x00CB => 'ậ',
        0x00CC => 'è',
        0x00CE => 'ẻ',
        0x00CF => 'ẽ',
        0x00D0 => 'é',
        0x00D1 => 'ẹ',
        0x00D2 => 'ề',
        0x00D3 => 'ể',
        0x00D4 => 'ễ',
        0x00D5 => 'ế',
        0x00D6 => 'ệ',
        0x00D7 => 'ì',
        0x00D8 => 'ỉ',
        0x00DC => 'ĩ',
        0x00DD => 'í',
        0x00DE => 'ị',
        0x00DF => 'ò',
        0x00E1 => 'ỏ',
        0x00E2 => 'õ',
        0x00E3 => 'ó',
        0x00E4 => 'ọ',
        0x00E5 => 'ồ',
        0x00E6 => 'ổ',
        0x00E7 => 'ỗ',
        0x00E8 => 'ố',
        0x00E9 => 'ộ',
        0x00EA => 'ờ',
        0x00EB => 'ở',
        0x00EC => 'ỡ',
        0x00ED => 'ớ',
        0x00EE => 'ợ',
        0x00EF => 'ù',
        0x00F1 => 'ủ',
        0x00F2 => 'ũ',
        0x00F3 => 'ú',
        0x00F4 => 'ụ',
        0x00F5 => 'ừ',
        0x00F6 => 'ử',
        0x00F7 => 'ữ',
        0x00F8 => 'ứ',
        0x00F9 => 'ự',
        0x00FA => 'ỳ',
        0x00FB => 'ỷ',
        0x00FC => 'ỹ',
        0x00FD => 'ý',
        0x00FE => 'ỵ',
        _ => ch,
    }
}

pub fn tcvn3_to_unicode(input: &str) -> String {
    input.chars().map(tcvn3_char).collect()
}

pub fn vni_windows_to_unicode(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;

    while i < chars.len() {
        let cur = chars[i];
        let next = chars.get(i + 1).copied();

        if cur == '\u{00D1}' {
            out.push('Đ');
            i += 1;
            continue;
        }
        if cur == '\u{00F1}' {
            out.push('đ');
            i += 1;
            continue;
        }

        if let Some(comb) = next.and_then(|n| combine_vni_pair(cur, n)) {
            out.push(comb);
            i += 2;
            continue;
        }

        out.push(cur);
        i += 1;
    }

    out
}

fn combine_vni_pair(base: char, mark: char) -> Option<char> {
    let upper = base.is_ascii_uppercase();
    let idx = match base.to_ascii_lowercase() {
        'a' => match mark as u32 {
            0x00F9 => Some('á'),
            0x00F8 => Some('à'),
            0x00FB => Some('ả'),
            0x00F5 => Some('ã'),
            0x00EF => Some('ạ'),
            0x00EA => Some('â'),
            0x00E1 => Some('ấ'),
            0x00E0 => Some('ầ'),
            0x00E5 => Some('ẩ'),
            0x00E3 => Some('ẫ'),
            0x00E4 => Some('ậ'),
            0x00E8 => Some('ă'),
            0x00E9 => Some('ắ'),
            0x00E6 => Some('ằ'),
            0x00FA => Some('ẳ'),
            0x00FC => Some('ẵ'),
            0x00EB => Some('ặ'),
            _ => None,
        },
        'e' => match mark as u32 {
            0x00F9 => Some('é'),
            0x00F8 => Some('è'),
            0x00FB => Some('ẻ'),
            0x00F5 => Some('ẽ'),
            0x00EF => Some('ẹ'),
            0x00EA => Some('ê'),
            0x00E1 => Some('ế'),
            0x00E0 => Some('ề'),
            0x00E5 => Some('ể'),
            0x00E3 => Some('ễ'),
            0x00E4 => Some('ệ'),
            _ => None,
        },
        'o' => match mark as u32 {
            0x00F9 => Some('ó'),
            0x00F8 => Some('ò'),
            0x00FB => Some('ỏ'),
            0x00F5 => Some('õ'),
            0x00EF => Some('ọ'),
            0x00EA => Some('ô'),
            0x00E1 => Some('ố'),
            0x00E0 => Some('ồ'),
            0x00E5 => Some('ổ'),
            0x00E3 => Some('ỗ'),
            0x00E4 => Some('ộ'),
            0x00F4 => Some('ơ'),
            _ => None,
        },
        'u' => match mark as u32 {
            0x00F9 => Some('ú'),
            0x00F8 => Some('ù'),
            0x00FB => Some('ủ'),
            0x00F5 => Some('ũ'),
            0x00EF => Some('ụ'),
            0x00F4 => Some('ư'),
            _ => None,
        },
        _ => None,
    }?;

    if upper {
        idx.to_uppercase().next()
    } else {
        Some(idx)
    }
}

// giữ nguyên toàn bộ thẻ html/thuộc tính/link và tính lại chính xác byte offset cho header cf_html
pub fn transform_cf_html(raw: &str, convert: fn(&str) -> String) -> String {
    let body_start = raw.find('<').unwrap_or(0);
    let body = &raw[body_start..];
    let transformed_body = transform_html_text_nodes(body, convert);

    let frag_start_marker = "<!--StartFragment-->";
    let frag_end_marker = "<!--EndFragment-->";
    let has_cf_header = raw[..body_start].contains("StartHTML:");
    if !has_cf_header {
        return transformed_body;
    }

    let header_template = "Version:0.9\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\n";
    let start_html = header_template.len();
    let end_html = start_html + transformed_body.len();
    let start_frag = transformed_body
        .find(frag_start_marker)
        .map(|pos| start_html + pos + frag_start_marker.len())
        .unwrap_or(start_html);
    let end_frag = transformed_body
        .find(frag_end_marker)
        .map(|pos| start_html + pos)
        .unwrap_or(end_html);

    format!(
        "Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\nStartFragment:{start_frag:010}\r\nEndFragment:{end_frag:010}\r\n{transformed_body}"
    )
}

fn transform_html_text_nodes(html: &str, convert: fn(&str) -> String) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    let mut skip_raw_tag = false;

    while !rest.is_empty() {
        if let Some(lt) = rest.find('<') {
            if lt > 0 {
                let text = &rest[..lt];
                if skip_raw_tag {
                    out.push_str(text);
                } else {
                    out.push_str(&convert(text));
                }
            }
            let after_lt = &rest[lt..];
            if let Some(gt) = after_lt.find('>') {
                let tag = &after_lt[..=gt];
                let tag_lower = tag.to_ascii_lowercase();
                if tag_lower.starts_with("<style") || tag_lower.starts_with("<script") {
                    skip_raw_tag = true;
                } else if tag_lower.starts_with("</style") || tag_lower.starts_with("</script") {
                    skip_raw_tag = false;
                }
                out.push_str(tag);
                rest = &after_lt[gt + 1..];
            } else {
                out.push_str(after_lt);
                break;
            }
        } else {
            if skip_raw_tag {
                out.push_str(rest);
            } else {
                out.push_str(&convert(rest));
            }
            break;
        }
    }

    out
}

// giữ nguyên control word rtf, bảng màu, bảng font và hyperlink khi chuyển mã chuỗi văn bản hiển thị
pub fn transform_rtf(raw: &str, convert: fn(&str) -> String) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut text_run = String::new();
    let mut i = 0usize;
    let mut depth = 0usize;
    let mut skip_depth: Option<usize> = None;

    let flush_run = |run: &mut String, dest: &mut String| {
        if run.is_empty() {
            return;
        }
        let converted = convert(run);
        for ch in converted.chars() {
            encode_rtf_char(ch, dest);
        }
        run.clear();
    };

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'{' {
            flush_run(&mut text_run, &mut out);
            depth += 1;
            if skip_depth.is_none() && starts_ignored_rtf_group(&raw[i..]) {
                skip_depth = Some(depth);
            }
            out.push('{');
            i += 1;
            continue;
        }
        if b == b'}' {
            flush_run(&mut text_run, &mut out);
            if skip_depth == Some(depth) {
                skip_depth = None;
            }
            depth = depth.saturating_sub(1);
            out.push('}');
            i += 1;
            continue;
        }
        if skip_depth.is_some() {
            let Some(ch) = raw.get(i..).and_then(|s| s.chars().next()) else {
                break;
            };
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }

        if b == b'\\' && i + 1 < bytes.len() {
            let next = bytes[i + 1];
            if next == b'\''
                && i + 3 < bytes.len()
                && bytes[i + 2].is_ascii_hexdigit()
                && bytes[i + 3].is_ascii_hexdigit()
                && let Some(hex_slice) = raw.get(i + 2..i + 4)
                && let Ok(hex_byte) = u8::from_str_radix(hex_slice, 16)
            {
                text_run.push(char::from(hex_byte));
                i += 4;
                continue;
            }
            if next == b'u'
                && let Some(slice) = raw.get(i..)
                && let Some((code_unit, consumed)) = parse_rtf_unicode_escape(slice)
                && let Some(ch) = char::from_u32(code_unit as u32)
            {
                text_run.push(ch);
                i += consumed;
                continue;
            }
            flush_run(&mut text_run, &mut out);
            let start = i;
            i += 1;
            if i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
                if i < bytes.len() && (bytes[i] == b'-' || bytes[i].is_ascii_digit()) {
                    i += 1;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                if i < bytes.len() && bytes[i] == b' ' {
                    i += 1;
                }
            } else if let Some(ch) = raw.get(i..).and_then(|s| s.chars().next()) {
                // nhảy đủ độ dài utf-8 để không cắt ngang ký tự đa byte ngay sau dấu backslash
                i += ch.len_utf8();
            }
            if let Some(ctrl) = raw.get(start..i) {
                out.push_str(ctrl);
            }
            continue;
        }

        if b == b'\r' || b == b'\n' {
            flush_run(&mut text_run, &mut out);
            out.push(b as char);
            i += 1;
            continue;
        }

        let Some(ch) = raw.get(i..).and_then(|s| s.chars().next()) else {
            break;
        };
        text_run.push(ch);
        i += ch.len_utf8();
    }

    flush_run(&mut text_run, &mut out);
    out
}

fn starts_ignored_rtf_group(slice: &str) -> bool {
    slice.starts_with("{\\*")
        || slice.starts_with("{\\fonttbl")
        || slice.starts_with("{\\colortbl")
        || slice.starts_with("{\\stylesheet")
        || slice.starts_with("{\\info")
}

fn parse_rtf_unicode_escape(slice: &str) -> Option<(u16, usize)> {
    let rest = slice.strip_prefix("\\u")?;
    let mut len = 0usize;
    let bytes = rest.as_bytes();
    if bytes.first() == Some(&b'-') {
        len = 1;
    }
    let digits_start = len;
    while len < bytes.len() && bytes[len].is_ascii_digit() {
        len += 1;
    }
    if len == digits_start {
        return None;
    }
    let val: i32 = rest[..len].parse().ok()?;
    let mut consumed = 2 + len;
    if slice.as_bytes().get(consumed) == Some(&b' ') {
        consumed += 1;
    }
    if slice.as_bytes().get(consumed) == Some(&b'?') {
        consumed += 1;
    }
    let code = if val < 0 {
        (val + 65536) as u16
    } else {
        val as u16
    };
    Some((code, consumed))
}

fn encode_rtf_char(ch: char, out: &mut String) {
    if ch == '\\' || ch == '{' || ch == '}' {
        out.push('\\');
        out.push(ch);
    } else if ch.is_ascii() {
        out.push(ch);
    } else {
        let mut buf = [0u16; 2];
        for &unit in ch.encode_utf16(&mut buf).iter() {
            let signed = unit as i16;
            out.push_str(&format!("\\u{signed}?"));
        }
    }
}

fn register_format(name: &str) -> u32 {
    let wide = to_wide_null(name);
    unsafe { RegisterClipboardFormatW(wide.as_ptr()) }
}

unsafe fn read_unicode_clipboard() -> Option<String> {
    let handle = unsafe { GetClipboardData(CF_UNICODETEXT) };
    if handle.is_null() {
        return None;
    }
    let ptr = unsafe { GlobalLock(handle) } as *const u16;
    if ptr.is_null() {
        return None;
    }
    let max_units = unsafe { GlobalSize(handle) } / 2;
    let mut len = 0usize;
    while len < max_units && unsafe { *ptr.add(len) } != 0 {
        len += 1;
    }
    let text = String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(ptr, len) });
    unsafe { GlobalUnlock(handle) };
    Some(text)
}

unsafe fn read_bytes_clipboard(fmt: u32) -> Option<Vec<u8>> {
    let handle = unsafe { GetClipboardData(fmt) };
    if handle.is_null() {
        return None;
    }
    let ptr = unsafe { GlobalLock(handle) } as *const u8;
    if ptr.is_null() {
        return None;
    }
    let size = unsafe { GlobalSize(handle) };
    let mut bytes = unsafe { core::slice::from_raw_parts(ptr, size) }.to_vec();
    unsafe { GlobalUnlock(handle) };
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    Some(bytes)
}

unsafe fn write_unicode_clipboard(text: &str) {
    let wide = to_wide_null(text);
    let byte_len = wide.len() * 2;
    let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, byte_len) };
    if hmem.is_null() {
        return;
    }
    let dst = unsafe { GlobalLock(hmem) } as *mut u16;
    if dst.is_null() {
        unsafe { GlobalFree(hmem) };
        return;
    }
    unsafe {
        ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
        GlobalUnlock(hmem);
        if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
            GlobalFree(hmem);
        }
    }
}

unsafe fn write_bytes_clipboard(fmt: u32, data: &[u8]) {
    let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, data.len() + 1) };
    if hmem.is_null() {
        return;
    }
    let dst = unsafe { GlobalLock(hmem) } as *mut u8;
    if dst.is_null() {
        unsafe { GlobalFree(hmem) };
        return;
    }
    unsafe {
        ptr::copy_nonoverlapping(data.as_ptr(), dst, data.len());
        *dst.add(data.len()) = 0;
        GlobalUnlock(hmem);
        if SetClipboardData(fmt, hmem).is_null() {
            GlobalFree(hmem);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tcvn3_converts_to_unicode_accurately() {
        // "TiÕng ViÖt" trong bảng mã TCVN3 -> "Tiếng Việt"
        let tcvn3 = "Ti\u{00D5}ng Vi\u{00D6}t";
        assert_eq!(tcvn3_to_unicode(tcvn3), "Tiếng Việt");
    }

    #[test]
    fn cf_html_preserves_bold_color_links_and_recomputes_offsets() {
        let body = "<html><body><!--StartFragment--><b style=\"color:red\">Ti\u{00D5}ng Vi\u{00D6}t</b> <a href=\"https://example.com\">Link</a><!--EndFragment--></body></html>";
        let raw = format!(
            "Version:0.9\r\nStartHTML:0000000105\r\nEndHTML:0000000200\r\nStartFragment:0000000130\r\nEndFragment:0000000190\r\n{body}"
        );
        let converted = transform_cf_html(&raw, convert_legacy_vietnamese_to_unicode);
        assert!(converted.contains("<b style=\"color:red\">Tiếng Việt</b>"));
        assert!(converted.contains("<a href=\"https://example.com\">Link</a>"));

        let end_html_line = converted
            .lines()
            .find(|l| l.starts_with("EndHTML:"))
            .unwrap();
        let end_html: usize = end_html_line
            .strip_prefix("EndHTML:")
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(end_html, converted.len());
    }

    #[test]
    fn rtf_preserves_formatting_and_hyperlinks_while_converting_text() {
        let rtf = "{\\rtf1{\\colortbl;\\red255\\green0\\blue0;}\\b Ti\\'d5ng Vi\\'d6t {\\*\\fldinst HYPERLINK \"https://example.com\"}}";
        let out = transform_rtf(rtf, convert_legacy_vietnamese_to_unicode);
        assert!(out.contains("{\\colortbl;\\red255\\green0\\blue0;}"));
        assert!(out.contains("\\b "));
        assert!(out.contains("{\\*\\fldinst HYPERLINK \"https://example.com\"}"));
        assert!(out.contains("\\u7871?"));
        assert!(out.contains("\\u7879?"));
    }

    #[test]
    fn rtf_malformed_utf8_escapes_never_panic() {
        let samples = [
            "{\\rtf1 \\'ế \\ế \\u-1? \\'zz \\}",
            "{\\rtf1 \\'d5\\",
            "{\\rtf1 \\tiếng\\'việt \\u",
            "{\\*\\fldinst Tiếng Việt} \\ế \\'\\0",
        ];
        for sample in samples {
            let out = transform_rtf(sample, convert_legacy_vietnamese_to_unicode);
            assert!(!out.is_empty());
        }
    }
}
