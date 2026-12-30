use crate::errors::{classify_vehicle_api_failure, NioError};
use nio_auth::NioCar;
use serde_json::Value;
use url::Url;

fn model_from_labels(labels: &str) -> Option<String> {
    let upper = labels.to_uppercase();
    for onvo in ["L60", "L80", "L90"] {
        if upper.contains(onvo) {
            return Some(onvo.to_string());
        }
    }
    let bytes = upper.as_bytes();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'E' && matches!(bytes[i + 1], b'S' | b'C' | b'T' | b'L' | b'P') {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j] == b' ' {
                j += 1;
            }
            let digits_start = j;
            while j < bytes.len() && bytes[j].is_ascii_digit() && j - digits_start < 2 {
                j += 1;
            }
            if j > digits_start {
                let mut end = j;
                let rest = &upper[j..];
                let trimmed = rest.trim_start_matches(' ');
                if trimmed.starts_with("TOURING") {
                    end = upper.len() - trimmed.len() + "TOURING".len();
                } else if trimmed.starts_with('T') {
                    end = upper.len() - trimmed.len() + 1;
                }
                let matched: String = upper[i..end]
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect();
                return Some(matched.replace("TOURING", "T"));
            }
        }
        i += 1;
    }
    // Last, so that an ES6 its owner calls 萤火虫 stays an ES6.
    (upper.contains("FIREFLY") || upper.contains("萤火虫")).then(|| "Firefly".to_string())
}

fn string_or_empty(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// The daemon downloads this address, so only NIO's and Firefly's own servers count.
fn picture_url(value: Option<&Value>) -> Option<String> {
    let url = Url::parse(value?.as_str()?).ok()?;
    let host = url.host_str()?;
    let from_nio = url.scheme() == "https"
        && (host.ends_with(".nio.com") || host.ends_with(".firefly.com.cn"));
    from_nio.then(|| url.to_string())
}

/// Names of the cars that are ordered but not delivered. They have an order number and no vehicle id.
pub fn ordered_vehicles_from_payload(body: &Value) -> Vec<String> {
    let data = body.get("data");
    let list = data
        .and_then(Value::as_array)
        .or_else(|| data?.get("cars")?.as_array());
    let id = |car: &Value| {
        let nested = car.pointer("/vehicle_profile/vehicle_id");
        let id = nested.or_else(|| car.get("vehicle_id"))?.as_str()?;
        (!id.is_empty()).then_some(())
    };
    list.into_iter()
        .flatten()
        .filter(|car| id(car).is_none() && car.get("vehicle_order_no").is_some())
        .map(|car| string_or_empty(car.get("display_name")))
        .filter(|name| !name.is_empty())
        .collect()
}

/// Mirrors `discoverVehicles` parsing once the HTTP response body is available.
pub fn discover_vehicles_from_payload(
    body: &Value,
    http_ok: bool,
    http_status: u16,
) -> Result<Vec<NioCar>, NioError> {
    let code = body
        .get("result_code")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !http_ok || code != "success" {
        return Err(classify_vehicle_api_failure(Some(body), http_status));
    }
    let data = body.get("data");
    let list = match data {
        Some(Value::Array(items)) => Some(items.as_slice()),
        Some(Value::Object(obj)) => obj.get("cars").and_then(Value::as_array).map(Vec::as_slice),
        _ => None,
    }
    .ok_or_else(|| NioError::generic("未能识别车辆列表"))?;

    let mut cars: Vec<NioCar> = Vec::new();
    for car in list {
        let profile = car.get("vehicle_profile");
        let id = profile
            .and_then(|p| p.get("vehicle_id"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| car.get("vehicle_id").and_then(Value::as_str))
            .unwrap_or("");
        let valid = (1..=100).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if !valid || cars.iter().any(|c| c.id == id) {
            continue;
        }
        let display = string_or_empty(car.get("display_name"));
        let auth_display = string_or_empty(car.get("auth_display_name"));
        let model_type = string_or_empty(car.get("model_type"));
        let name = if !display.is_empty() {
            display
        } else if !auth_display.is_empty() {
            auth_display
        } else if !model_type.is_empty() {
            model_type
        } else {
            "蔚来".to_string()
        };
        let labels = [
            car.get("model_type"),
            profile.and_then(|p| p.get("model_type")),
            car.get("model_name"),
            profile.and_then(|p| p.get("model_name")),
            Some(&Value::String(name.clone())),
        ]
        .into_iter()
        .flatten()
        .map(|v| string_or_empty(Some(v)))
        .collect::<Vec<_>>()
        .join(" ");
        let model = model_from_labels(&labels);
        cars.push(NioCar {
            id: id.to_string(),
            name,
            model,
            image: picture_url(car.get("image").or_else(|| car.get("resource"))),
        });
    }
    Ok(cars)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onvo_car_list_reads_vehicle_id_and_resource_image() {
        let payload = serde_json::json!({
            "result_code": "success",
            "data": [{
                "account_id": "100000001",
                "display_name": "L90 六座版Pro",
                "resource": "https://cdn-hydrus.nio.com/car.png",
                "vehicle_id": "onvo-veh-1"
            }]
        });
        let cars = discover_vehicles_from_payload(&payload, true, 200).unwrap();
        assert_eq!(cars.len(), 1);
        assert_eq!(cars[0].id, "onvo-veh-1");
        assert_eq!(cars[0].model.as_deref(), Some("L90"));
        assert_eq!(
            cars[0].image.as_deref(),
            Some("https://cdn-hydrus.nio.com/car.png")
        );
    }

    #[test]
    fn extracts_model_codes() {
        assert_eq!(model_from_labels("ET5 2024").as_deref(), Some("ET5"));
        assert_eq!(model_from_labels("ES6 TOURING").as_deref(), Some("ES6T"));
        assert_eq!(model_from_labels("EC 6").as_deref(), Some("EC6"));
        assert_eq!(model_from_labels("ES8"), Some("ES8".to_string()));
        assert_eq!(model_from_labels("NIO"), None);
        assert_eq!(model_from_labels("L90 六座版Pro").as_deref(), Some("L90"));
        assert_eq!(model_from_labels("乐道 L80").as_deref(), Some("L80"));
        assert_eq!(model_from_labels("ONVO L60").as_deref(), Some("L60"));
        for label in ["萤火虫", "firefly 自在版"] {
            assert_eq!(model_from_labels(label).as_deref(), Some("Firefly"));
        }
        assert_eq!(model_from_labels("ES6 萤火虫").as_deref(), Some("ES6"));
    }
}
