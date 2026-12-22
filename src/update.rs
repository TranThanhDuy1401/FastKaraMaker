// About > Check for updates: hỏi GitHub xem có bản mới hơn bản đang chạy không
use serde_json::Value;
use std::time::Duration;

const API: &str = "https://api.github.com/repos/TranThanhDuy1401/FastKaraMaker/releases?per_page=10";

// Một bản phát hành trên GitHub
pub struct Release {
    pub version: String, // tên tag, ví dụ "v0.1.1-beta2"
    pub url: String,     // trang tải về
}

// "v0.1.1-beta2" -> (0, 1, 1, Some(("beta", 2))). Bản chính thức thì phần cuối là None
type Parsed = (u32, u32, u32, Option<(String, u32)>);

fn parse(text: &str) -> Option<Parsed> {
    let text = text.trim().trim_start_matches('v');
    // Phần số kết thúc ở ký tự đầu tiên không phải số hoặc dấu chấm
    let cut = text.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(text.len());
    let mut numbers = text[..cut].trim_end_matches('.').split('.').map(|n| n.parse::<u32>());
    let (major, minor, patch) = (numbers.next()?.ok()?, numbers.next()?.ok()?, numbers.next()?.ok()?);
    // Phần còn lại là beta / rc..., chịu cả "-beta1" lẫn ".beta1"
    let rest = text[cut..].trim_start_matches(['-', '.', '~']);
    if rest.is_empty() {
        return Some((major, minor, patch, None));
    }
    let name: String = rest.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    let number = rest[name.len()..].trim_start_matches('.').parse().unwrap_or(0);
    Some((major, minor, patch, Some((name, number))))
}

// So hai phiên bản: bản chính thức mới hơn mọi bản beta cùng số
fn compare(a: &Parsed, b: &Parsed) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)).then_with(|| match (&a.3, &b.3) {
        (None, None) => Equal,
        (None, Some(_)) => Greater,
        (Some(_), None) => Less,
        (Some(x), Some(y)) => x.cmp(y),
    })
}

// Ok(Some) = có bản mới, Ok(None) = đang dùng bản mới nhất, Err = không hỏi được
pub fn check(current: &str) -> Result<Option<Release>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).build().into();
    let text = agent
        .get(API)
        .header("User-Agent", "FastKaraMaker")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let list: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let mine = parse(current).ok_or(crate::i18n::tr("Cannot read the current version", "Không đọc được phiên bản hiện tại"))?;

    let mut best: Option<(Parsed, Release)> = None;
    for item in list.as_array().into_iter().flatten() {
        if item["draft"].as_bool().unwrap_or(false) {
            continue;
        }
        let (Some(tag), Some(url)) = (item["tag_name"].as_str(), item["html_url"].as_str()) else { continue };
        let Some(version) = parse(tag) else { continue };
        if best.as_ref().map_or(true, |(b, _)| compare(&version, b).is_gt()) {
            best = Some((version, Release { version: tag.to_string(), url: url.to_string() }));
        }
    }
    Ok(best.filter(|(v, _)| compare(v, &mine).is_gt()).map(|(_, r)| r))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn newer(a: &str, b: &str) -> bool {
        compare(&parse(a).unwrap(), &parse(b).unwrap()).is_gt()
    }

    #[test]
    fn versions() {
        assert!(newer("v0.1.1-beta2", "0.1.1-beta1"));
        assert!(newer("0.1.1", "0.1.1-beta9"));
        assert!(newer("0.2.0-beta1", "0.1.9"));
        assert!(newer("v0.1.1-beta10", "0.1.1-beta2"));
        assert!(newer("0.1.1-beta1", "v0.1.0.beta3"));
        assert!(!newer("0.1.1-beta1", "0.1.1-beta1"));
    }
}
