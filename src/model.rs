//! Plain data types shared by fetching, caching and rendering.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Day {
    pub date: NaiveDate,
    pub count: u32,
    pub level: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RepoStat {
    pub name: String,
    pub stars: u32,
    pub language: Option<String>,
    #[serde(default)]
    pub language_color: Option<String>,
    pub commits_year: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Event {
    pub repo: String,
    pub text: String,
    pub at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Snapshot {
    pub login: String,
    pub fetched_at: i64,
    pub total: u32,
    pub weeks: Vec<Vec<Day>>,
    pub repo_count: u32,
    pub followers: u32,
    pub stars: u32,
    pub repos: Vec<RepoStat>,
    pub events: Vec<Event>,
}
