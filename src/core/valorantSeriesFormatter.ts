import { EmbedBuilder } from 'discord.js';
import { LEAGUE_BRANDING } from './leagueBranding.js';
import type { ValorantMapSummary, ValorantSeriesSummary } from '../providers/valorant/valorantSeriesSummary.js';

function formatMapLine(map: ValorantMapSummary, codeA: string, codeB: string): string {
  const halves =
    map.teamAAttack !== null &&
    map.teamADefense !== null &&
    map.teamBDefense !== null &&
    map.teamBAttack !== null
      ? ` (${codeA} ${map.teamAAttack}/${map.teamADefense} • ${codeB} ${map.teamBDefense}/${map.teamBAttack})`
      : '';
  const duration = map.duration ? ` • ${map.duration}` : '';
  return `**Map ${map.mapNumber} (${map.mapName}):** ${codeA} **${map.teamAScore}–${map.teamBScore}** ${codeB}${halves}${duration}`;
}

function formatTopPerformers(map: ValorantMapSummary): string {
  const combined = [...map.teamAPlayers, ...map.teamBPlayers].sort(
    (a, b) => (b.rating ?? 0) - (a.rating ?? 0) || b.acs - a.acs
  );
  if (combined.length === 0) return '_Player stats unavailable_';
  return combined
    .slice(0, 3)
    .map(
      (p) =>
        `• **${p.ign}** (${p.teamTag}, ${p.agent}) — ${p.acs} ACS | ${p.kills}/${p.deaths}/${p.assists} | ${p.adr} ADR`
    )
    .join('\n');
}

export function formatValorantSeriesStatsEmbed(
  series: ValorantSeriesSummary,
  mapNumber?: number
): EmbedBuilder {
  const branding = LEAGUE_BRANDING.valorant;
  const statusLabel = series.completed ? 'Final' : 'Live / In Progress';
  const descLines = [
    `**Status:** ${statusLabel} (BO${series.bestOf})`,
    `**Series Score:** ${series.teamA.name} **${series.teamA.mapWins} – ${series.teamB.mapWins}** ${series.teamB.name}`,
  ];
  if (series.veto) {
    descLines.push(`**Veto:** ${series.veto.slice(0, 220)}`);
  }

  const embed = new EmbedBuilder()
    .setColor(branding.color)
    .setAuthor({ name: branding.authorText })
    .setTitle(
      `${branding.emoji} [${series.tournamentName}] ${series.teamA.name} vs ${series.teamB.name} — Series Breakdown`
    )
    .setDescription(descLines.join('\n'))
    .setFooter({ text: `Valorant Esports • Source: ${series.source.toUpperCase()}` });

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
    embed.addFields({
      name: 'Player of the Match (Series MVP)',
      value: `**${series.mvp.ign}** (${series.mvp.teamCode}) — ${series.mvp.avgAcs} ACS • ${series.mvp.avgAdr} ADR • ${series.mvp.totalKills}/${series.mvp.totalDeaths}/${series.mvp.totalAssists}${ratingPart}`,
    });
  }

  const tsMs = Date.parse(series.scheduledStartUtc);
  if (!Number.isNaN(tsMs) && tsMs > 0) {
    embed.setTimestamp(new Date(tsMs));
  }
  return embed;
}
