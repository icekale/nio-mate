use crate::urls::md5_hex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidgetAlgo {
    Md5Append,
    Md5Prepend,
    Md5AppendKey,
}

impl WidgetAlgo {
    pub fn parse(value: &str) -> Self {
        match value {
            "md5_prepend" => Self::Md5Prepend,
            "md5_append_key" => Self::Md5AppendKey,
            _ => Self::Md5Append,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidgetParams {
    pub region: String,
    pub app_id: String,
    pub timestamp: String,
    pub lang: String,
    pub vehicle_id: String,
    pub app_ver: String,
    pub device_id: String,
    pub widget_functions: String,
    pub widget_size: String,
    pub sign: Option<String>,
}

impl WidgetParams {
    /// Ordered exactly like the Postman/URLSearchParams builder.
    pub fn ordered_pairs(&self) -> Vec<(&'static str, &str)> {
        let mut pairs = vec![
            ("region", self.region.as_str()),
            ("app_id", self.app_id.as_str()),
            ("timestamp", self.timestamp.as_str()),
            ("lang", self.lang.as_str()),
            ("vehicle_id", self.vehicle_id.as_str()),
            ("app_ver", self.app_ver.as_str()),
            ("device_id", self.device_id.as_str()),
            ("widget_functions", self.widget_functions.as_str()),
            ("widget_size", self.widget_size.as_str()),
        ];
        if let Some(sign) = self.sign.as_deref() {
            pairs.push(("sign", sign));
        }
        pairs
    }
}

/// Sorted `key=value` query of the 9 signed widget params (excludes sign).
pub fn widget_canonical_query(params: &WidgetParams) -> String {
    let mut entries = [
        ("region", params.region.as_str()),
        ("app_id", params.app_id.as_str()),
        ("timestamp", params.timestamp.as_str()),
        ("lang", params.lang.as_str()),
        ("vehicle_id", params.vehicle_id.as_str()),
        ("app_ver", params.app_ver.as_str()),
        ("device_id", params.device_id.as_str()),
        ("widget_functions", params.widget_functions.as_str()),
        ("widget_size", params.widget_size.as_str()),
    ];
    entries.sort_by(|a, b| a.0.cmp(b.0));
    entries
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

pub fn compute_widget_sign(params: &WidgetParams, secret: &str, algo: WidgetAlgo) -> String {
    let base = widget_canonical_query(params);
    match algo {
        WidgetAlgo::Md5Prepend => md5_hex(&format!("{secret}{base}")),
        WidgetAlgo::Md5AppendKey => md5_hex(&format!("{base}&key={secret}")),
        WidgetAlgo::Md5Append => md5_hex(&format!("{base}{secret}")),
    }
}
