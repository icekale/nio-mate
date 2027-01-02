use std::collections::BTreeMap;

/// Tokens and headers are pasted by hand, and a Chinese character or a full-width quote slips in
/// easily. HTTP has no place for one, so this says where it is before the request fails.
pub fn header_value(name: &str, value: &str) -> Result<String, String> {
    match value.chars().position(|ch| ch > '\u{ff}') {
        None => Ok(value.to_string()),
        Some(before) => Err(format!(
            "{name} 的第 {} 个字不能用，里面只能有英文、数字和半角符号，请重新复制。",
            before + 1
        )),
    }
}

/// The headers that have a value, checked with [`header_value`].
pub fn sanitize_headers(
    headers: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    let filled = headers.iter().filter(|(_, value)| !value.is_empty());
    filled
        .map(|(name, value)| Ok((name.clone(), header_value(name, value)?)))
        .collect()
}

/// A token the way the `Authorization` header wants it, whether or not it was pasted with `Bearer `.
pub fn normalize_bearer_token(
    pasted: Option<&str>,
    setting: &str,
) -> Result<Option<String>, String> {
    let token = pasted.unwrap_or_default().trim();
    if token.is_empty() {
        return Ok(None);
    }
    let token = header_value(setting, token.strip_prefix("Bearer ").unwrap_or(token))?;
    Ok(Some(format!("Bearer {token}")))
}
