//! Finds GIFs on GIPHY with the user's own key. Only what is typed in the GIF tab goes there.

use serde_json::Value;

pub const BAD_KEY: &str = "GIPHY does not accept this key.";

#[derive(Debug, Clone, PartialEq)]
pub struct Gif {
    pub id: String,
    /// A small moving picture for the panel.
    pub small: String,
    /// The video that is sent.
    pub video: String,
    pub width: u32,
    pub height: u32,
}

/// A request that gives up, because without a limit a lost connection would block its caller for good.
pub fn get(url: &str) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
    ureq::get(url).config().timeout_global(Some(std::time::Duration::from_secs(20))).build()
}

/// Searches, or lists what is popular now when `words` is empty.
pub fn find(key: &str, words: &str) -> Result<Vec<Gif>, String> {
    let kind = if words.is_empty() { "trending" } else { "search" };
    let mut request = get(&format!("https://api.giphy.com/v1/gifs/{kind}")).query("api_key", key).query("limit", "24").query("rating", "pg-13");
    if !words.is_empty() {
        request = request.query("q", words);
    }
    let answer = request.call().map_err(|problem| match problem {
        ureq::Error::StatusCode(401 | 403) => BAD_KEY.to_string(),
        ureq::Error::StatusCode(429) => "Too many searches for this key. Try again later.".to_string(),
        _ => "Could not reach GIPHY.".to_string(),
    })?;
    let answer: Value = serde_json::from_reader(answer.into_body().into_reader()).map_err(|_| "GIPHY gave an answer Waless cannot read.")?;
    Ok(parse(&answer))
}

fn parse(answer: &Value) -> Vec<Gif> {
    let one = |gif: &Value| {
        // Addresses come from outside, so only GIPHY's own are followed.
        let link = |v: &Value| {
            let url = v.as_str()?;
            let host = url.strip_prefix("https://")?.split('/').next()?;
            let plain = host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
            (plain && host.ends_with(".giphy.com")).then(|| url.to_string())
        };
        let number = |v: &Value| v.as_str()?.parse::<u32>().ok().filter(|n| (1..5000).contains(n));
        let images = &gif["images"];
        Some(Gif {
            id: gif["id"].as_str()?.into(),
            small: link(&images["fixed_height_small"]["webp"])?,
            video: link(&images["original"]["mp4"])?,
            width: number(&images["original"]["width"])?,
            height: number(&images["original"]["height"])?,
        })
    };
    answer["data"].as_array().into_iter().flatten().filter_map(one).collect()
}

pub fn download(url: &str) -> Option<Vec<u8>> {
    get(url).call().ok()?.body_mut().with_config().limit(16 << 20).read_to_vec().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_complete_gifs_from_giphy_itself() {
        let gif = |host: &str| {
            serde_json::json!({ "id": "a", "images": {
                "fixed_height_small": { "webp": format!("https://{host}/a/100.webp") },
                "original": { "mp4": "https://media1.giphy.com/a/giphy.mp4", "width": "480", "height": "270" } } })
        };
        let found = parse(&serde_json::json!({ "data": [gif("media0.giphy.com"), gif("giphy.com.evil.example"), gif("evil.example?.giphy.com"), { "id": "b" }] }));
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].width, found[0].height, found[0].small.as_str()), (480, 270, "https://media0.giphy.com/a/100.webp"));
        assert!(parse(&serde_json::json!({ "meta": {} })).is_empty());
    }
}
