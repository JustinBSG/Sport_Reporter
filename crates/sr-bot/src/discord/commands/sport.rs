//! Shared sport command helpers matching `src/discord/commands/sport.ts`.

use chrono::{DateTime, Utc};
use sr_core::domain::{BoxError, BoxFuture, CanonicalMatch, LeagueCode, MatchStatus};
use sr_core::embed::EmbedBuilder;
use sr_core::league_branding::league_branding;
use sr_core::xml::parse_date_ms;
use sr_db::SubscriptionRepository;
use sr_engine::format_discord_timestamp;
use sr_nba::{add_utc_days, format_espn_date};

use crate::discord::commands::{AutocompleteInteraction, CommandReply, SlashInteraction};

const LOOKBACK_BATCH_SIZE: i64 = 3;

pub async fn handle_team_autocomplete(
    league: LeagueCode,
    interaction: &dyn AutocompleteInteraction,
    repo: &SubscriptionRepository,
) -> Result<(), BoxError> {
    let Some((focused_name, focused_value)) = interaction.focused() else {
        return interaction.respond(Vec::new()).await;
    };
    if focused_name != "team" {
        return interaction.respond(Vec::new()).await;
    }

    let teams = repo
        .search_catalog(league, focused_value, 25)
        .unwrap_or_default();
    let choices = teams
        .into_iter()
        .map(|team| {
            let alias = team
                .aliases
                .first()
                .map(String::as_str)
                .unwrap_or(team.external_team_id.as_str());
            let mut name = format!("{} ({alias})", team.display_name);
            name.truncate(100);
            (name, team.external_team_id)
        })
        .collect();
    interaction.respond(choices).await
}

fn schedule_labels(league: LeagueCode) -> (&'static str, &'static str, &'static str, &'static str) {
    match league {
        LeagueCode::Nba => (
            "NBA team",
            "Upcoming NBA Schedule",
            "Upcoming NBA Schedule (Next 7 Days)",
            "NBA games found in the next 7 days.",
        ),
        LeagueCode::Epl => (
            "EPL club",
            "Upcoming Schedule",
            "Upcoming EPL Schedule (Next 14 Days)",
            "EPL matches found in the next 14 days.",
        ),
        LeagueCode::Lol => (
            "LoL team",
            "Upcoming LoL Schedule",
            "Upcoming LoL Esports Schedule",
            "LoL Esports matches found.",
        ),
        LeagueCode::Valorant => (
            "Valorant team",
            "Upcoming Valorant Schedule",
            "Upcoming Valorant Esports Schedule",
            "Valorant Esports matches found.",
        ),
        LeagueCode::Cs2 => (
            "CS2 team",
            "Upcoming CS2 Schedule",
            "Upcoming CS2 Esports Schedule",
            "CS2 Esports matches found.",
        ),
    }
}

pub async fn show_schedule<F, Fut>(
    league: LeagueCode,
    interaction: &dyn SlashInteraction,
    repo: &SubscriptionRepository,
    now: DateTime<Utc>,
    fetch_schedule: F,
) -> Result<(), BoxError>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Vec<CanonicalMatch>, BoxError>>,
{
    let raw_team = interaction.get_string("team").map(ToOwned::to_owned);
    interaction.defer_ephemeral().await?;

    let (label, team_title, title, empty) = schedule_labels(league);
    let team = match raw_team.as_deref() {
        Some(query) => {
            let found = repo
                .search_catalog(league, query, 1)
                .ok()
                .and_then(|mut v| v.pop());
            if found.is_none() {
                return interaction
                    .edit_reply(CommandReply::content(format!(
                        "Could not match {label} \"{query}\". Use autocomplete or check team spelling."
                    )))
                    .await;
            }
            found
        }
        None => None,
    };

    let mut upcoming: Vec<CanonicalMatch> = fetch_schedule()
        .await?
        .into_iter()
        .filter(|m| {
            matches!(m.status, MatchStatus::Scheduled | MatchStatus::InProgress)
                && match &team {
                    Some(t) => {
                        m.home_team_id == t.external_team_id || m.away_team_id == t.external_team_id
                    }
                    None => true,
                }
        })
        .collect();
    upcoming.sort_by_key(|m| parse_date_ms(&m.scheduled_start_utc).unwrap_or(i64::MAX));
    upcoming.truncate(10);

    let lines: Vec<String> = upcoming
        .iter()
        .map(|m| {
            let matchup = if league == LeagueCode::Nba {
                format!("{} @ {}", m.away_name, m.home_name)
            } else {
                format!("[{}] {} vs {}", m.tournament_name, m.home_name, m.away_name)
            };
            format!(
                "• **{matchup}** — {}",
                format_discord_timestamp(&m.scheduled_start_utc, true)
            )
        })
        .collect();

    let branding = league_branding(league);
    let full_title = match &team {
        Some(t) => format!("{} {team_title} — {}", branding.emoji, t.display_name),
        None => format!("{} {title}", branding.emoji),
    };
    let description = if lines.is_empty() {
        format!("No upcoming scheduled {empty}")
    } else {
        lines.join("\n")
    };

    let embed = EmbedBuilder::new()
        .color(branding.color)
        .author(branding.author_text)
        .title(full_title)
        .description(description)
        .timestamp(now.to_rfc3339())
        .build();

    interaction
        .edit_reply(CommandReply::embeds(vec![embed]))
        .await
}

pub async fn find_latest_completed_match<F>(
    lookback_days: i64,
    team_id: &str,
    now: DateTime<Utc>,
    fetch_day: F,
) -> Result<Option<CanonicalMatch>, BoxError>
where
    F: Fn(String) -> BoxFuture<'static, Result<Vec<CanonicalMatch>, BoxError>>,
{
    let mut offset = 0;
    while offset <= lookback_days {
        let mut futures = Vec::new();
        let mut i = offset;
        while i < offset + LOOKBACK_BATCH_SIZE && i <= lookback_days {
            futures.push(fetch_day(format_espn_date(add_utc_days(now, -i))));
            i += 1;
        }
        for fut in futures {
            let day = fut.await?;
            let mut latest: Option<CanonicalMatch> = None;
            for m in day {
                if m.status != MatchStatus::Final {
                    continue;
                }
                if m.home_team_id != team_id && m.away_team_id != team_id {
                    continue;
                }
                let m_ts = parse_date_ms(&m.scheduled_start_utc).unwrap_or(i64::MIN);
                let latest_ts = latest
                    .as_ref()
                    .and_then(|cur| parse_date_ms(&cur.scheduled_start_utc))
                    .unwrap_or(i64::MIN);
                if latest.is_none() || m_ts > latest_ts {
                    latest = Some(m);
                }
            }
            if latest.is_some() {
                return Ok(latest);
            }
        }
        offset += LOOKBACK_BATCH_SIZE;
    }
    Ok(None)
}

pub fn truncate_code_block(block: String, max_len: usize) -> String {
    if block.len() <= max_len {
        return block;
    }
    let mut end = max_len.saturating_sub(4);
    while end > 0 && !block.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n```", &block[..end])
}

pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}
