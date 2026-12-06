// the social side of anilist, only for people who connected it: your profile, the people you
// follow and what they read. nothing here can post text, it only reads and follows.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::i18n::t;

const API: &str = "https://graphql.anilist.co";
// anilist allows about 30 requests a minute, these are spread out a little
const GAP: Duration = Duration::from_millis(700);

const PROFILE_FIELDS: &str = "id name avatar { large } bannerImage isFollowing isFollower statistics { manga { count chaptersRead } }";
const MEDIA_FIELDS: &str = "id title { userPreferred } coverImage { large }";

#[derive(Clone, Debug, Default)]
pub struct Profile {
    pub id: i64,
    pub name: String,
    pub avatar: Option<String>,
    pub banner: Option<String>,
    pub manga_count: i64,
    pub chapters_read: i64,
    pub is_following: bool,
    pub is_follower: bool,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct Media {
    pub id: i64,
    pub title: String,
    pub cover: Option<String>,
}

// one "read chapter 19 of ..." entry of someone you follow
#[derive(Clone, Debug, Default)]
pub struct Activity {
    pub id: i64,
    pub user: Person,
    pub status: String,
    pub progress: String,
    pub created_at: i64,
    pub media: Media,
}

#[derive(Clone, Debug, Default)]
pub struct Person {
    pub id: i64,
    pub name: String,
    pub avatar: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Reading {
    pub media: Media,
    pub status: String,
    pub progress: i64,
}

fn call(token: &str, query: &str, variables: Value) -> Result<Value, String> {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    for _ in 0..2 {
        {
            let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(at) = *last {
                if at.elapsed() < GAP {
                    std::thread::sleep(GAP - at.elapsed());
                }
            }
            *last = Some(Instant::now());
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            .build()
            .into();
        let mut response = agent
            .post(API)
            .header("Authorization", &format!("Bearer {token}"))
            .header("Accept", "application/json")
            .send_json(json!({ "query": query, "variables": variables }))
            .map_err(|_| t("Couldn't reach AniList.").to_string())?;
        let status = response.status().as_u16();
        if status == 429 {
            std::thread::sleep(Duration::from_secs(5));
            continue;
        }
        let body: Value = response.body_mut().read_json().unwrap_or(Value::Null);
        if !(200..300).contains(&status) {
            let message = body["errors"][0]["message"].as_str().unwrap_or("unknown error");
            return Err(format!("AniList: {message}"));
        }
        return Ok(body["data"].clone());
    }
    Err(t("AniList is busy, try again in a minute.").to_string())
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn url(value: &Value) -> Option<String> {
    value.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

fn profile_from(value: &Value) -> Profile {
    Profile {
        id: value["id"].as_i64().unwrap_or_default(),
        name: text(&value["name"]),
        avatar: url(&value["avatar"]["large"]),
        banner: url(&value["bannerImage"]),
        manga_count: value["statistics"]["manga"]["count"].as_i64().unwrap_or_default(),
        chapters_read: value["statistics"]["manga"]["chaptersRead"].as_i64().unwrap_or_default(),
        is_following: value["isFollowing"].as_bool().unwrap_or(false),
        is_follower: value["isFollower"].as_bool().unwrap_or(false),
    }
}

fn media_from(value: &Value) -> Media {
    Media { id: value["id"].as_i64().unwrap_or_default(), title: text(&value["title"]["userPreferred"]), cover: url(&value["coverImage"]["large"]) }
}

fn person_from(value: &Value) -> Person {
    Person {
        id: value["id"].as_i64().unwrap_or_default(),
        name: text(&value["name"]),
        avatar: url(&value["avatar"]["medium"]).or_else(|| url(&value["avatar"]["large"])),
    }
}

// your own profile, or someone else's with their id
pub fn profile(token: &str, user_id: Option<i64>) -> Result<Profile, String> {
    let data = match user_id {
        Some(id) => call(token, &format!("query ($id: Int) {{ User(id: $id) {{ {PROFILE_FIELDS} }} }}"), json!({ "id": id }))?["User"].clone(),
        None => call(token, &format!("query {{ Viewer {{ {PROFILE_FIELDS} }} }}"), json!({}))?["Viewer"].clone(),
    };
    if data.is_null() {
        return Err(t("Couldn't load this profile.").to_string());
    }
    Ok(profile_from(&data))
}

// what the people you follow read lately, newest first
pub fn feed(token: &str, page: i32) -> Result<(Vec<Activity>, bool), String> {
    let query = format!(
        "query ($page: Int) {{ Page(page: $page, perPage: 25) {{ pageInfo {{ hasNextPage }} \
         activities(isFollowing: true, type: MANGA_LIST, sort: ID_DESC) {{ ... on ListActivity {{ \
         id status progress createdAt user {{ id name avatar {{ medium }} }} media {{ {MEDIA_FIELDS} }} }} }} }} }}"
    );
    let data = call(token, &query, json!({ "page": page }))?;
    let items = data["Page"]["activities"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter(|a| !a["media"].is_null())
                .map(|a| Activity {
                    id: a["id"].as_i64().unwrap_or_default(),
                    user: person_from(&a["user"]),
                    status: text(&a["status"]),
                    progress: text(&a["progress"]),
                    created_at: a["createdAt"].as_i64().unwrap_or_default(),
                    media: media_from(&a["media"]),
                })
                .collect()
        })
        .unwrap_or_default();
    Ok((items, data["Page"]["pageInfo"]["hasNextPage"].as_bool().unwrap_or(false)))
}

// the people someone follows
pub fn following(token: &str, user_id: i64) -> Result<Vec<Person>, String> {
    let query = "query ($id: Int!) { Page(perPage: 50) { following(userId: $id, sort: USERNAME) { id name avatar { medium } } } }";
    let data = call(token, query, json!({ "id": user_id }))?;
    Ok(data["Page"]["following"].as_array().map(|l| l.iter().map(person_from).collect()).unwrap_or_default())
}

// someone's manga, the ones touched last first
pub fn reading(token: &str, user_id: i64) -> Result<Vec<Reading>, String> {
    let query = format!(
        "query ($id: Int) {{ Page(perPage: 30) {{ mediaList(userId: $id, type: MANGA, sort: UPDATED_TIME_DESC) {{ \
         status progress media {{ {MEDIA_FIELDS} }} }} }} }}"
    );
    let data = call(token, &query, json!({ "id": user_id }))?;
    Ok(data["Page"]["mediaList"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|e| Reading { media: media_from(&e["media"]), status: text(&e["status"]), progress: e["progress"].as_i64().unwrap_or_default() })
                .collect()
        })
        .unwrap_or_default())
}

// follows or unfollows, returns whether you follow them afterwards
pub fn toggle_follow(token: &str, user_id: i64) -> Result<bool, String> {
    let data = call(token, "mutation ($id: Int) { ToggleFollow(userId: $id) { isFollowing } }", json!({ "id": user_id }))?;
    Ok(data["ToggleFollow"]["isFollowing"].as_bool().unwrap_or(false))
}

// "read chapter" and the like come in english from anilist
pub fn action(status: &str, progress: &str) -> String {
    let progress = progress.trim();
    match status.trim() {
        "read chapter" if !progress.is_empty() => crate::i18n::tf("read chapter {n}", &[("n", &progress)]),
        "reread chapter" if !progress.is_empty() => crate::i18n::tf("reread chapter {n}", &[("n", &progress)]),
        "completed" => t("finished").to_string(),
        "plans to read" => t("plans to read").to_string(),
        "dropped" => t("dropped").to_string(),
        "paused reading" => t("paused").to_string(),
        other if progress.is_empty() => other.to_string(),
        other => format!("{other} {progress}"),
    }
}
