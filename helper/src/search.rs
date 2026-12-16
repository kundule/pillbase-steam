use serde::Serialize;
use steamworks::{
    AppIDs, AppId, Client, PublishedFileId, QueryResults, UGCQueryType, UGCStatisticType, UGCType,
};

use crate::callback::pump;
use crate::search_params::SearchParams;
use crate::workshop::{WorkshopDetails, WorkshopPreview};

const APP_ID: u32 = 431_960;
const HTTPS_PREFIX: &str = "https://";
const YOUTUBE_ID_LEN: usize = 11;
/// What Steam's friends cache answers for a user it has not loaded yet
const UNKNOWN_NAME: &str = "[unknown]";

#[derive(Serialize)]
struct NativeItem {
    id: String,
    title: String,
    preview_url: String,
    file_size: u64,
    subscriptions: u64,
    tags: String,
    /// Ricelin: items this one requires (Wallpaper Engine presets list their base wallpaper here)
    children: Vec<String>,
    workshop: WorkshopDetails,
}

/// Ricelin: one page of results, with Steam's total for the whole query
#[derive(Serialize)]
#[allow(clippy::struct_field_names)] // `page` is the JSON field the shell reads
pub struct Page {
    pub total: u32,
    pub page: u32,
    pub results: Vec<serde_json::Value>,
    /// owners whose names Steam did not have cached: ask with request_user_information, answered later
    #[serde(skip)]
    pub unknown_owners: Vec<u64>,
}

fn query_type(code: u64) -> UGCQueryType {
    match code {
        0 => UGCQueryType::RankedByVote,
        1 => UGCQueryType::RankedByPublicationDate,
        9 => UGCQueryType::RankedByTotalUniqueSubscriptions,
        21 => UGCQueryType::RankedByLastUpdatedDate,
        _ => UGCQueryType::RankedByTrend,
    }
}

fn workshop_preview(value: String, preview_type: u32) -> Option<WorkshopPreview> {
    match preview_type {
        0 if value.starts_with(HTTPS_PREFIX) => Some(WorkshopPreview::Image { url: value }),
        1 if value.len() == YOUTUBE_ID_LEN
            && value.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_')) =>
        {
            Some(WorkshopPreview::Youtube { id: value })
        }
        _ => None,
    }
}

/// Steam's cached name for a user, or "" when it has none yet
pub fn cached_name(client: &Client, owner: u64) -> String {
    let name = client.friends().get_friend(steamworks::SteamId::from_raw(owner)).name();
    if name == UNKNOWN_NAME { String::new() } else { name }
}

fn map_results(
    client: &Client,
    results: &QueryResults<'_>,
    page: u32,
    only_wallpaper_engine: bool,
) -> Page {
    let wallpaper_engine = AppId(APP_ID);
    let mut output = Vec::with_capacity(results.returned_results() as usize);
    let mut unknown_owners = Vec::new();
    for index in 0..results.returned_results() {
        let Some(item) = results.get(index) else {
            continue;
        };
        if only_wallpaper_engine && item.consumer_app_id != Some(wallpaper_engine) {
            continue;
        }
        let subscriptions = results.statistic(index, UGCStatisticType::Subscriptions);
        let previews = results
            .additional_previews(index)
            .into_iter()
            .filter_map(|(value, preview_type)| workshop_preview(value, preview_type))
            .collect();
        let children = if item.num_children > 0 {
            results
                .get_children(index)
                .unwrap_or_default()
                .into_iter()
                .map(|child| child.0.to_string())
                .collect()
        } else {
            Vec::new()
        };
        let owner = item.owner.raw();
        let creator_name = cached_name(client, owner);
        if creator_name.is_empty() && !unknown_owners.contains(&owner) {
            unknown_owners.push(owner);
        }
        output.push(serde_json::json!(NativeItem {
            id: item.published_file_id.0.to_string(),
            title: item.title,
            preview_url: results.preview_url(index).unwrap_or_default(),
            file_size: u64::from(item.file_size),
            subscriptions: subscriptions.unwrap_or_default(),
            tags: item.tags.join(", "),
            children,
            workshop: WorkshopDetails {
                description: item.description,
                creator_id: owner.to_string(),
                creator_name,
                subscriptions,
                votes_up: Some(item.num_upvotes),
                votes_down: Some(item.num_downvotes),
                time_created: u64::from(item.time_created),
                time_updated: u64::from(item.time_updated),
                previews,
            },
        }));
    }
    Page { total: results.total_results(), page, results: output, unknown_owners }
}

/// Starts a Workshop search; `done` runs from a later `run_callbacks` with the page or an error.
pub fn start_search(
    client: &Client,
    params: &SearchParams,
    done: impl FnOnce(Result<Page, String>) + Send + 'static,
) {
    let wallpaper_engine = AppId(APP_ID);
    let exact = params.query.parse::<u64>().ok();
    let handle = if let Some(id) = exact {
        client.ugc().query_item(PublishedFileId(id))
    } else {
        client.ugc().query_all(
            query_type(params.query_type),
            UGCType::Items,
            AppIDs::Both { creator: wallpaper_engine, consumer: wallpaper_engine },
            params.page,
        )
    };
    let handle = match handle {
        Ok(handle) => handle,
        Err(error) => return done(Err(format!("query failed: {error:?}"))),
    };
    let handle = handle
        .set_return_long_description(true)
        .set_return_additional_previews(true)
        .set_return_children(true);
    let handle = if exact.is_some() {
        handle
    } else {
        let mut handle = handle.set_return_metadata(false).set_match_any_tag(false);
        if !params.query.is_empty() {
            handle = handle.set_search_text(&params.query);
        }
        for tag in &params.required_tags {
            if !tag.is_empty() {
                handle = handle.add_required_tag(tag);
            }
        }
        for tag in &params.excluded_tags {
            if !tag.is_empty() {
                handle = handle.add_excluded_tag(tag);
            }
        }
        if params.query_type == 3 {
            handle = handle.set_ranked_by_trend_days(params.trend_days);
        }
        handle
    };

    let page = params.page;
    let names = client.clone();
    handle.fetch(move |result| {
        done(match result {
            Err(error) => Err(format!("fetch failed: {error:?}")),
            Ok(results) => Ok(map_results(&names, &results, page, exact.is_some())),
        });
    });
}

/// Ricelin: full details (children included) for specific items, in the same shape as search results.
pub fn start_details(
    client: &Client,
    ids: &[u64],
    done: impl FnOnce(Result<Page, String>) + Send + 'static,
) {
    if ids.is_empty() {
        return done(Ok(Page { total: 0, page: 1, results: Vec::new(), unknown_owners: Vec::new() }));
    }
    let handle = match client.ugc().query_items(ids.iter().copied().map(PublishedFileId).collect()) {
        Ok(handle) => handle,
        Err(error) => return done(Err(format!("query failed: {error:?}"))),
    };
    let handle = handle
        .set_return_long_description(true)
        .set_return_additional_previews(true)
        .set_return_children(true);
    let names = client.clone();
    handle.fetch(move |result| {
        done(match result {
            Err(error) => Err(format!("fetch failed: {error:?}")),
            Ok(results) => Ok(map_results(&names, &results, 1, true)),
        });
    });
}

/// One-shot search for the command line (upstream's `search` command), now with total and page.
pub async fn run(client: &Client, params: &SearchParams) -> Result<Page, String> {
    let (sender, receiver) = std::sync::mpsc::sync_channel::<Result<Page, String>>(1);
    start_search(client, params, move |result| {
        let _ = sender.send(result);
    });
    pump(|| client.run_callbacks(), &receiver, 20, "search").await?
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
