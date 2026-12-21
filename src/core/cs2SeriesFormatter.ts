import { EmbedBuilder } from 'discord.js';
import { LEAGUE_BRANDING } from './leagueBranding.js';
import type { Cs2MapSummary, Cs2SeriesSummary } from '../providers/cs2/cs2SeriesSummary.js';

function formatMapLine(map: Cs2MapSummary, codeA: string, codeB: string): string {
  const halves =
    map.teamACt !== null &&
    map.teamAT !== null &&
    map.teamBCt !== null &&
    map.teamBT !== null
      ? ` (CT ${map.teamACt}/T ${map.teamAT} • CT ${map.teamBCt}/T ${map.teamBT})`
      : '';
  return `**Map ${map.mapNumber} (${map.mapName}):** ${codeA} **${map.teamAScore}–${map.teamBScore}** ${codeB}${halves}`;
}

function formatTopPerformers(map: Cs2MapSummary): string {
  const combined = [...map.teamAPlayers, ...map.teamBPlayers].sort(
    (a, b) => (b.rating ?? 0) - (a.rating ?? 0) || b.adr - a.adr || b.kdDiff - a.kdDiff
  );
  if (combined.length === 0) return '_Player stats unavailable_';
  return combined
    .slice(0, 3)
    .map((p) => {
      const rating = p.rating !== null ? p.rating.toFixed(2) : '—';
      const kast = p.kastPct !== null ? `${p.kastPct.toFixed(1)}%` : '—';
      return `• **${p.ign}** (${p.teamTag}) — ${rating} R3.0 | ${p.adr.toFixed(1)} ADR | ${p.kills}-${p.deaths} | ${kast} KAST`;
    })
    .join('\n');
}

export function formatCs2SeriesStatsEmbed(
  series: Cs2SeriesSummary,
  mapNumber?: number
): EmbedBuilder {
  const branding = LEAGUE_BRANDING.cs2;
  const statusLabel = series.completed ? 'Final' : 'Live / In Progress';
  const descLines = [
    `**Status:** ${statusLabel} (BO${series.bestOf})`,
    `**Series Score:** ${series.teamA.name} **${series.teamA.mapWins} – ${series.teamB.mapWins}** ${series.teamB.name}`,
  ];
  if (series.veto) {
    descLines.push(`**Veto:** ${series.veto.slice(0, 240)}`);
  }

  const embed = new EmbedBuilder()
    .setColor(branding.color)
    .setAuthor({ name: branding.authorText })
    .setTitle(
      `${branding.emoji} [${series.tournamentName}] ${series.teamA.name} vs ${series.teamB.name} — Series Breakdown`
    )
    .setDescription(descLines.join('\n'))
    .setFooter({ text: `CS2 Esports • Source: ${series.source.toUpperCase()}` });

  const targetMaps =
    mapNumber !== undefined
      ? series.maps.filter((m) => m.mapNumber === mapNumber)
      : series.maps;

  if (targetMaps.length > 0) {
    const mapLines = targetMaps.map((m) =>
      formatMapLine(m, series.teamA.code, series.teamB.code)
    );
    embed.addFields({
      name: mapNumber !== undefined ? `Map ${mapNumber} Summary` : 'Maps',
      value: mapLines.join('\n').slice(0, 1024),
    });

    const featured = targetMaps[targetMaps.length - 1];
    if (featured) {
      embed.addFields({
        name: `Top Performers — Map ${featured.mapNumber} (${featured.mapName})`,
        value: formatTopPerformers(featured).slice(0, 1024),
      });
    }
  } else {
    embed.addFields({
      name: 'Maps',
      value: '_Detailed per-map stats have not been published yet._',
    });
  }

  if (series.completed && series.mvp && mapNumber === undefined) {
    const ratingPart = series.mvp.avgRating !== null ? ` • Rating ${series.mvp.avgRating.toFixed(2)}` : '';
    const kastPart = series.mvp.avgKastPct !== null ? ` • ${series.mvp.avgKastPct.toFixed(1)}% KAST` : '';
    const diffStr = series.mvp.kdDiff >= 0 ? `+${series.mvp.kdDiff}` : String(series.mvp.kdDiff);
    embed.addFields({
      name: 'Player of the Match (Series MVP)',
      value: `**${series.mvp.ign}** (${series.mvp.teamCode}) — ${series.mvp.totalKills}-${series.mvp.totalDeaths} (${diffStr}) • ${series.mvp.avgAdr.toFixed(1)} ADR${kastPart}${ratingPart}`,
    });
  }

  const tsMs = Date.parse(series.scheduledStartUtc);
  if (!Number.isNaN(tsMs) && tsMs > 0) {
    embed.setTimestamp(new Date(tsMs));
  }
  return embed;
}
