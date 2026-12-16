import { EmbedBuilder } from 'discord.js';
import { formatLolChampionWithZhTw } from '../providers/lol/championNamesZhTw.js';
import type { LolGameSummary, LolSeriesSummary } from '../providers/lol/lolSeriesSummary.js';
import { LEAGUE_BRANDING } from './leagueBranding.js';

function formatK(value: number): string {
  return value >= 1000 ? `${(value / 1000).toFixed(1)}K` : String(Math.round(value));
}

function formatBanList(bans: readonly string[]): string {
  if (bans.length === 0) {
    return 'None';
  }
  return bans.map((champ) => formatLolChampionWithZhTw(champ)).join(', ');
}

function summarizeGameLine(game: LolGameSummary): string {
  const b = game.blueTeam;
  const r = game.redTeam;
  const winnerCode = b.won ? b.code : r.code;
  return [
    `**Winner:** ${winnerCode} (${game.durationText})`,
    `**K/D/A:** ${b.code} ${b.kills}/${b.deaths}/${b.assists} vs ${r.code} ${r.kills}/${r.deaths}/${r.assists}`,
    `**Gold:** ${b.code} ${formatK(b.gold)} vs ${r.code} ${formatK(r.gold)}`,
    `**Obj (T / D / B):** ${b.code} ${b.towers}/${b.dragons}/${b.barons} vs ${r.code} ${r.towers}/${r.dragons}/${r.barons}`,
    `**Bans:** ${b.code} [${formatBanList(b.bans)}] | ${r.code} [${formatBanList(r.bans)}]`,
  ]
    .join('\n')
    .slice(0, 1024);
}

export function formatLolSeriesStatsEmbed(
  series: LolSeriesSummary,
  gameNumber?: number
): EmbedBuilder {
  const branding = LEAGUE_BRANDING.lol;
  const statusLabel = series.completed ? 'Final Series' : 'Live Series';
  const targetGames =
    gameNumber !== undefined
      ? series.games.filter((g) => g.gameNumber === gameNumber)
      : series.games;

  const embed = new EmbedBuilder()
    .setColor(branding.color)
    .setAuthor({ name: branding.authorText })
    .setTitle(
      `${branding.emoji} [${series.tournamentName}] ${series.teamA.code} ${series.teamA.score} - ${series.teamB.score} ${series.teamB.code} — ${statusLabel}`
    )
    .setDescription(
      gameNumber !== undefined
        ? `Showing Game ${gameNumber} stats and data graphic.`
        : series.completed && series.mvp
          ? `Series complete. **Player of the Match:** **${series.mvp.playerName}** (${series.mvp.teamCode}, ${series.mvp.seriesKills}/${series.mvp.seriesDeaths}/${series.mvp.seriesAssists} KDA, ${series.mvp.killParticipationPct}% KP).`
          : `Series in progress (${series.games.length} completed map(s) shown; MVP card generates after the full BO${series.bestOf} ends).`
    );

  for (const game of targetGames.slice(0, 5)) {
    embed.addFields({
      name: `Game ${game.gameNumber} — ${game.blueTeam.code} (Blue) vs ${game.redTeam.code} (Red)`,
      value: summarizeGameLine(game),
    });
  }

  return embed;
}
