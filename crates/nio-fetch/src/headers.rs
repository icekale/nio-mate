use std::collections::BTreeMap;

fn is_ascii_header_value(value: &str) -> bool {
    value.chars().all(|ch| (ch as u32) <= 0xFF)
}

/// Rejects characters above U+00FF (Node fetch ByteString constraint).
pub fn assert_ascii_header_value(field: &str, value: &str) -> Result<String, String> {
    if is_ascii_header_value(value) {
        return Ok(value.to_string());
    }
    let idx = value
        .chars()
        .position(|ch| (ch as u32) > 255)
        .map(|i| i + 1)
        .unwrap_or(0);
    Err(format!(
        "{field} 含非法字符（第 {idx} 位），HTTP 头只能是英文。请填写 Postman 复制的 Bearer Token，不要用「你的BearerToken」等中文占位符。"
    ))
}

pub fn sanitize_headers(
    headers: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for (key, value) in headers {
        if value.is_empty() {
            continue;
        }
        out.insert(key.clone(), assert_ascii_header_value(key, value)?);
    }
    Ok(out)
}

pub fn normalize_bearer_token(
    raw: Option<&str>,
    field_name: &str,
) -> Result<Option<String>, String> {
    let Some(token) = raw.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    let checked = assert_ascii_header_value(field_name, token)?;
    if checked.starts_with("Bearer ") {
        Ok(Some(checked))
    } else {
        Ok(Some(format!("Bearer {checked}")))
    }
}
