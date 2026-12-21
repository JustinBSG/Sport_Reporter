import { EmbedBuilder } from 'discord.js';
import { getLeagueBranding, LEAGUE_BRANDING } from './leagueBranding.js';
import type { NbaGameSummary } from '../providers/espn/nbaSummary.js';
import type { EplMatchSummary } from '../providers/espn/eplSummary.js';
import type { LolSeriesSummary } from '../providers/lol/lolSeriesSummary.js';
import type { ValorantSeriesSummary } from '../providers/valorant/valorantSeriesSummary.js';
import type { Cs2SeriesSummary } from '../providers/cs2/cs2SeriesSummary.js';
import type {
  CanonicalMatch,
  CanonicalResult,
  CanonicalRoster,
  LeagueCode,
  TeamLineup,
  TrackedMatchRecord,
} from '../domain/types.js';

const SCORE_PATTERN = /\b\d+\s*[-–:]\s*\d+\b/;
const OUTCOME_WORD_PATTERN = /\b(winner|won|beats?|defeats?|overtime|sweep|draw|upset)\b/i;
const SPOILER_BLOCK_PATTERN = /\|\|[\s\S]*?\|\|/g;
const NON_EMPTY_SPOILER_PATTERN = /\|\|[^|]+?\|\|/;

export function formatDiscordTimestamp(isoUtc: string, relative = true): string {
  const ms = Date.parse(isoUtc);
  if (Number.isNaN(ms)) {
    return isoUtc;
  }
  const unix = Math.floor(ms / 1000);
  return relative ? `<t:${unix}:F> (<t:${unix}:R>)` : `<t:${unix}:F>`;
}

function formatLineupField(lineup: TeamLineup): { name: string; value: string; inline: boolean } {
  const title = lineup.formation ? `${lineup.teamName} (${lineup.formation})` : lineup.teamName;
  if (lineup.players.length === 0) {
    return {
      name: title,
      value: '_Roster details not published yet_',
      inline: true,
    };
  }

  const lines = lineup.players.slice(0, 15).map((player) =>
    player.position ? `• ${player.name} (${player.position})` : `• ${player.name}`
  );

  return {
    name: title,
    value: lines.join('\n').slice(0, 1024),
    inline: true,
  };
}

export function formatPreGameEmbed(
  match: Pick<CanonicalMatch | TrackedMatchRecord, 'tournamentName' | 'homeName' | 'awayName' | 'scheduledStartUtc'> & {
    leagueCode?: LeagueCode;
  },
  roster: CanonicalRoster
): EmbedBuilder {
  const branding = getLeagueBranding(match.leagueCode, match.tournamentName);
  const qualityLabel =
    roster.quality === 'confirmed'
      ? 'Confirmed Starting Lineup'
      : roster.quality === 'expected'
        ? 'Expected / Active Roster'
        : 'Match Reminder (Lineup Not Yet Published)';

  const descriptionLines = [
    `**Status:** ${qualityLabel}`,
    `**Start:** ${formatDiscordTimestamp(match.scheduledStartUtc)}`,
  ];
  if (roster.note) {
    descriptionLines.push(`_${roster.note}_`);
  }

  const embed = new EmbedBuilder()
    .setColor(branding.color)
    .setAuthor({ name: branding.authorText })
    .setTitle(`${branding.emoji} [${match.tournamentName}] ${match.homeName} vs ${match.awayName} — Pre-Game`)
    .setDescription(descriptionLines.join('\n'));

  if (roster.quality !== 'unavailable') {
    embed.addFields(formatLineupField(roster.home), formatLineupField(roster.away));
  }

  return embed;
}

export function formatFinalResultEmbed(
  match: Pick<CanonicalMatch | TrackedMatchRecord, 'tournamentName' | 'homeName' | 'awayName' | 'scheduledStartUtc'> & {
    leagueCode?: LeagueCode;
  },
  result: CanonicalResult
): EmbedBuilder {
  const branding = getLeagueBranding(match.leagueCode, match.tournamentName);
  const outcomeLine = result.isDraw
    ? `Draw — ${match.homeName} ${result.homeScore} - ${result.awayScore} ${match.awayName}`
    : `Winner: ${result.winnerName ?? 'TBD'} — ${match.homeName} ${result.homeScore} - ${result.awayScore} ${match.awayName}`;

  const startText = formatDiscordTimestamp(match.scheduledStartUtc, false);

  return new EmbedBuilder()
    .setColor(branding.color)
    .setAuthor({ name: branding.authorText })
    .setTitle(`${branding.emoji} [${match.tournamentName}] ${match.homeName} vs ${match.awayName} — Final Result`)
    .setDescription(`**Match Time:** ${startText}\n**Result:** ||${outcomeLine}||`);
}

function formatLivingTopPlayers(summary: NbaGameSummary): string {
  const formatSide = (teamAbbr: string, players: NbaGameSummary['home']['players']) => {
    const top = players
      .filter((p) => !p.didNotPlay)
      .sort((a, b) => b.points - a.points || b.rebounds - a.rebounds || b.assists - a.assists)
      .slice(0, 2)
      .map((p) => `${p.shortName} ${p.points}p/${p.rebounds}r/${p.assists}a`);
    return `${teamAbbr}: ${top.length > 0 ? top.join(', ') : 'TBD'}`;
  };
  return `${formatSide(summary.away.abbreviation, summary.away.players)}\n${formatSide(summary.home.abbreviation, summary.home.players)}`;
}

function formatLivingLinescores(summary: NbaGameSummary): string {
  const periods = Math.max(summary.home.linescores.length, summary.away.linescores.length, 4);
  const labels = Array.from({ length: periods }, (_, i) => (i < 4 ? `Q${i + 1}` : `OT${i - 3}`)).join(' | ');
  const awayQ = Array.from({ length: periods }, (_, i) => String(summary.away.linescores[i] ?? 0)).join(' | ');
  const homeQ = Array.from({ length: periods }, (_, i) => String(summary.home.linescores[i] ?? 0)).join(' | ');
  return `${labels}\n${summary.away.abbreviation}: ${awayQ} (Total ${summary.away.score})\n${summary.home.abbreviation}: ${homeQ} (Total ${summary.home.score})`;
}

export function formatNbaLivingCardEmbed(
  match: Pick<CanonicalMatch | TrackedMatchRecord, 'tournamentName' | 'homeName' | 'awayName' | 'scheduledStartUtc'> & {
    leagueCode?: LeagueCode;
  },
  summary: NbaGameSummary,
  stageLabel: string
): EmbedBuilder {
  const branding = LEAGUE_BRANDING.nba;
  const startText = formatDiscordTimestamp(match.scheduledStartUtc, false);

  const titleSuffix = summary.completed ? 'Final Result' : 'Live Updates';
  const scoreLine = summary.completed
    ? `${summary.home.winner ? summary.home.teamName : summary.away.teamName} wins — ${summary.away.teamName} ${summary.away.score} - ${summary.home.score} ${summary.home.teamName}`
    : `${stageLabel}: ${summary.away.teamName} ${summary.away.score} - ${summary.home.score} ${summary.home.teamName}`;

  const teamSplits = [
    `${summary.away.abbreviation}: FG ${summary.away.stats.fg} (${summary.away.stats.fgPct}%), 3PT ${summary.away.stats.threePt}, REB ${summary.away.stats.rebounds}, AST ${summary.away.stats.assists}`,
    `${summary.home.abbreviation}: FG ${summary.home.stats.fg} (${summary.home.stats.fgPct}%), 3PT ${summary.home.stats.threePt}, REB ${summary.home.stats.rebounds}, AST ${summary.home.stats.assists}`,
  ].join('\n');

  return new EmbedBuilder()
    .setColor(branding.color)
    .setAuthor({ name: branding.authorText })
    .setTitle(`${branding.emoji} [${match.tournamentName}] ${match.homeName} vs ${match.awayName} — ${titleSuffix}`)
    .setDescription(
      [
        `**Match Time:** ${startText}`,
        `**Progress:** ${stageLabel}`,
        `**Score:** ||${scoreLine}||`,
      ].join('\n')
    )
    .addFields(
      { name: 'Quarter Linescore', value: `||${formatLivingLinescores(summary)}||` },
      { name: 'Team Stats', value: `||${teamSplits}||` },
      { name: 'Top Performers', value: `||${formatLivingTopPlayers(summary)}||` }
    )
    .setFooter({ text: 'Tap spoiler bars to reveal scores, or click below for box score & charts.' });
}

function padSpoilerContent(text: string, width: number = 46): string {
  return text.length >= width ? text : `${text}${' '.repeat(width - text.length)}`;
}

function formatLolGoldCompact(gold: number): string {
  return gold >= 1000 ? `${(gold / 1000).toFixed(1)}K` : String(Math.round(gold));
}

export function formatLolLivingCardEmbed(
  match: Pick<CanonicalMatch | TrackedMatchRecord, 'tournamentName' | 'homeName' | 'awayName' | 'scheduledStartUtc'> & {
    leagueCode?: LeagueCode;
  },
  series: LolSeriesSummary,
  stageLabel: string
): EmbedBuilder {
  const branding = LEAGUE_BRANDING.lol;
  const startText = formatDiscordTimestamp(match.scheduledStartUtc, false);

  const titleSuffix = series.completed ? 'Final Result' : 'Live Series';
  const winnerTeam =
    series.winnerTeamId === series.teamA.teamId
      ? series.teamA
      : series.winnerTeamId === series.teamB.teamId
        ? series.teamB
        : null;

  const seriesScoreText = series.completed && winnerTeam
    ? `${winnerTeam.name} wins — ${series.teamA.code} ${series.teamA.score} - ${series.teamB.score} ${series.teamB.code}`
    : `${stageLabel}: ${series.teamA.code} ${series.teamA.score} - ${series.teamB.score} ${series.teamB.code}`;

  const totalSlots = Math.max(1, Math.min(5, series.bestOf || series.games.length || 3));
  const mapLines: string[] = [];
  for (let slot = 1; slot <= totalSlots; slot += 1) {
    const game = series.games.find((g) => g.gameNumber === slot);
    if (game) {
      const winnerCode = game.blueTeam.won ? game.blueTeam.code : game.redTeam.code;
      const summary = `${winnerCode} win (${game.durationText}) | ${game.blueTeam.code} ${game.blueTeam.kills}-${game.redTeam.kills} ${game.redTeam.code}`;
      mapLines.push(`Game ${slot}: ||${padSpoilerContent(summary)}||`);
    } else if (series.completed) {
      mapLines.push(`Game ${slot}: ||${padSpoilerContent('Not played (series concluded)')}||`);
    } else {
      mapLines.push(`Game ${slot}: ||${padSpoilerContent('Pending / Not yet completed')}||`);
    }
  }

  const latestGame = series.games[series.games.length - 1];
  const latestSummary = latestGame
    ? [
        `Map ${latestGame.gameNumber}: ${latestGame.blueTeam.code} (Blue) ${latestGame.blueTeam.kills}/${latestGame.blueTeam.deaths}/${latestGame.blueTeam.assists}, ${formatLolGoldCompact(latestGame.blueTeam.gold)}, ${latestGame.blueTeam.towers}T/${latestGame.blueTeam.dragons}D/${latestGame.blueTeam.barons}B`,
        `vs ${latestGame.redTeam.code} (Red) ${latestGame.redTeam.kills}/${latestGame.redTeam.deaths}/${latestGame.redTeam.assists}, ${formatLolGoldCompact(latestGame.redTeam.gold)}, ${latestGame.redTeam.towers}T/${latestGame.redTeam.dragons}D/${latestGame.redTeam.barons}B`,
      ].join('\n')
    : 'Awaiting first completed map stats.';

  const mvpLine =
    series.completed && series.mvp
      ? `\n**MVP:** ||${series.mvp.playerName} (${series.mvp.teamCode}, ${series.mvp.seriesKills}/${series.mvp.seriesDeaths}/${series.mvp.seriesAssists})||`
      : '';

  return new EmbedBuilder()
    .setColor(branding.color)
    .setAuthor({ name: branding.authorText })
    .setTitle(`${branding.emoji} [${match.tournamentName}] ${match.homeName} vs ${match.awayName} — ${titleSuffix}`)
    .setDescription(
      [
        `**Match Time:** ${startText}`,
        `**Progress:** ${stageLabel}`,
        `**Series Score:** ||${padSpoilerContent(seriesScoreText, 40)}||${mvpLine}`,
      ].join('\n')
    )
    .addFields(
      { name: 'Series Maps', value: mapLines.join('\n').slice(0, 1024) },
      { name: 'Latest Map Summary', value: `||${padSpoilerContent(latestSummary)}||` }
    )
    .setFooter({
      text: 'Tap spoiler bars to reveal scores, or click below for game graphs & post-series MVP.',
    });
}

export function formatValorantLivingCardEmbed(
  match: Pick<CanonicalMatch | TrackedMatchRecord, 'tournamentName' | 'homeName' | 'awayName' | 'scheduledStartUtc'>,
  series: ValorantSeriesSummary,
  stageLabel: string
): EmbedBuilder {
  const branding = LEAGUE_BRANDING.valorant;
  const startText = formatDiscordTimestamp(match.scheduledStartUtc, false);

  const titleSuffix = series.completed ? 'Final Result' : 'Live Series';
  const winnerTeam = series.teamA.winner
    ? series.teamA
    : series.teamB.winner
      ? series.teamB
      : null;

  const seriesScoreText =
    series.completed && winnerTeam
      ? `${winnerTeam.name} wins — ${series.teamA.code} ${series.teamA.mapWins} - ${series.teamB.mapWins} ${series.teamB.code}`
      : `${stageLabel}: ${series.teamA.code} ${series.teamA.mapWins} - ${series.teamB.mapWins} ${series.teamB.code}`;

  const totalSlots = Math.max(1, Math.min(5, series.bestOf || series.maps.length || 3));
  const mapLines: string[] = [];
  for (let slot = 1; slot <= totalSlots; slot += 1) {
    const map = series.maps.find((m) => m.mapNumber === slot);
    if (map) {
      const winnerCode =
        map.winnerSide === 'a'
          ? series.teamA.code
          : map.winnerSide === 'b'
            ? series.teamB.code
            : 'TBD';
      const halves =
        map.teamAAttack !== null && map.teamADefense !== null
          ? ` | ${map.teamAAttack}/${map.teamADefense}`
          : '';
      const summary = `${map.mapName}: ${winnerCode} win (${series.teamA.code} ${map.teamAScore}-${map.teamBScore} ${series.teamB.code}${halves})`;
      mapLines.push(`Map ${slot}: ||${padSpoilerContent(summary, 52)}||`);
    } else if (series.completed) {
      mapLines.push(`Map ${slot}: ||${padSpoilerContent('Not played (series concluded)', 52)}||`);
    } else {
      mapLines.push(`Map ${slot}: ||${padSpoilerContent('Pending / Not yet completed', 52)}||`);
    }
  }

  const latestMap = series.maps[series.maps.length - 1];
  const latestSummary = latestMap
    ? [
        `Map ${latestMap.mapNumber} (${latestMap.mapName}): ${series.teamA.code} ${latestMap.teamAScore}-${latestMap.teamBScore} ${series.teamB.code}`,
        latestMap.duration ? `Duration: ${latestMap.duration}` : 'Completed',
      ].join(' | ')
    : 'Awaiting first completed map stats.';

  const mvpLine =
    series.completed && series.mvp
      ? `\n**MVP:** ||${series.mvp.ign} (${series.mvp.teamCode}, ${series.mvp.avgAcs} ACS, ${series.mvp.totalKills}/${series.mvp.totalDeaths}/${series.mvp.totalAssists})||`
      : '';

  return new EmbedBuilder()
    .setColor(branding.color)
    .setAuthor({ name: branding.authorText })
    .setTitle(`${branding.emoji} [${match.tournamentName}] ${match.homeName} vs ${match.awayName} — ${titleSuffix}`)
    .setDescription(
      [
        `**Match Time:** ${startText}`,
        `**Progress:** ${stageLabel}`,
        `**Series Score:** ||${padSpoilerContent(seriesScoreText, 44)}||${mvpLine}`,
      ].join('\n')
    )
    .addFields(
      { name: 'Series Maps', value: mapLines.join('\n').slice(0, 1024) },
      { name: 'Latest Map Summary', value: `||${padSpoilerContent(latestSummary, 52)}||` }
    )
    .setFooter({
      text: 'Tap spoiler bars to reveal scores, or click below for map graphs & post-series MVP.',
    });
}

export function formatCs2LivingCardEmbed(
  match: Pick<CanonicalMatch | TrackedMatchRecord, 'tournamentName' | 'homeName' | 'awayName' | 'scheduledStartUtc'>,
  series: Cs2SeriesSummary,
  stageLabel: string
): EmbedBuilder {
  const branding = LEAGUE_BRANDING.cs2;
  const startText = formatDiscordTimestamp(match.scheduledStartUtc, false);

  const titleSuffix = series.completed ? 'Final Result' : 'Live Series';
  const winnerTeam = series.teamA.winner
    ? series.teamA
    : series.teamB.winner
      ? series.teamB
      : null;

  const seriesScoreText =
    series.completed && winnerTeam
      ? `${winnerTeam.name} wins — ${series.teamA.code} ${series.teamA.mapWins} - ${series.teamB.mapWins} ${series.teamB.code}`
      : `${stageLabel}: ${series.teamA.code} ${series.teamA.mapWins} - ${series.teamB.mapWins} ${series.teamB.code}`;

  const totalSlots = Math.max(1, Math.min(5, series.bestOf || series.maps.length || 3));
  const mapLines: string[] = [];
  for (let slot = 1; slot <= totalSlots; slot += 1) {
    const map = series.maps.find((m) => m.mapNumber === slot);
    if (map) {
      const winnerCode =
        map.winnerSide === 'a'
          ? series.teamA.code
          : map.winnerSide === 'b'
            ? series.teamB.code
            : 'TBD';
      const halves =
        map.teamACt !== null && map.teamAT !== null
          ? ` | CT ${map.teamACt}/T ${map.teamAT}`
          : '';
      const summary = `${map.mapName}: ${winnerCode} win (${series.teamA.code} ${map.teamAScore}-${map.teamBScore} ${series.teamB.code}${halves})`;
      mapLines.push(`Map ${slot}: ||${padSpoilerContent(summary, 54)}||`);
    } else if (series.completed) {
      mapLines.push(`Map ${slot}: ||${padSpoilerContent('Not played (series concluded)', 54)}||`);
    } else {
      mapLines.push(`Map ${slot}: ||${padSpoilerContent('Pending / Not yet completed', 54)}||`);
    }
  }

  const latestMap = series.maps[series.maps.length - 1];
  const latestSummary = latestMap
    ? [
        `Map ${latestMap.mapNumber} (${latestMap.mapName}): ${series.teamA.code} ${latestMap.teamAScore}-${latestMap.teamBScore} ${series.teamB.code}`,
        latestMap.teamACt !== null && latestMap.teamAT !== null
          ? `CT ${latestMap.teamACt}/T ${latestMap.teamAT} vs CT ${latestMap.teamBCt ?? 0}/T ${latestMap.teamBT ?? 0}`
          : 'Completed',
      ].join(' | ')
    : 'Awaiting first completed map stats.';

  const mvpLine =
    series.completed && series.mvp
      ? `\n**MVP:** ||${series.mvp.ign} (${series.mvp.teamCode}, ${series.mvp.avgAdr.toFixed(1)} ADR, ${series.mvp.totalKills}-${series.mvp.totalDeaths}${series.mvp.avgRating !== null ? `, R3.0 ${series.mvp.avgRating.toFixed(2)}` : ''})||`
      : '';

  return new EmbedBuilder()
    .setColor(branding.color)
    .setAuthor({ name: branding.authorText })
    .setTitle(`${branding.emoji} [${match.tournamentName}] ${match.homeName} vs ${match.awayName} — ${titleSuffix}`)
    .setDescription(
      [
        `**Match Time:** ${startText}`,
        `**Progress:** ${stageLabel}`,
        `**Series Score:** ||${padSpoilerContent(seriesScoreText, 44)}||${mvpLine}`,
      ].join('\n')
    )
    .addFields(
      { name: 'Series Maps', value: mapLines.join('\n').slice(0, 1024) },
      { name: 'Latest Map Summary', value: `||${padSpoilerContent(latestSummary, 54)}||` }
    )
    .setFooter({
      text: 'Tap spoiler bars to reveal scores, or click below for map graphs & post-series MVP.',
    });
}

function formatEplGoalLineForLivingCard(summary: EplMatchSummary): string {
  const formatTeam = (team: EplMatchSummary['home']) => {
    const goals = summary.keyEvents.filter(
      (e) =>
        e.kind === 'goal' &&
        ((e.teamId && e.teamId === team.teamId) ||
          (e.teamName && team.teamName.toLowerCase().includes(e.teamName.toLowerCase())))
    );
    if (goals.length === 0) {
      return `${team.abbreviation}: None`;
    }
    const items = goals.slice(0, 6).map((g) => {
      const last = (g.playerName ?? 'Goal').split(/\s+/).at(-1) ?? 'Goal';
      const min = g.clockDisplay || `${g.minute}'`;
      const tag = g.isOwnGoal ? ' OG' : g.isPenalty ? ' Pen' : '';
      return `${last} ${min}${tag}`;
    });
    return `${team.abbreviation}: ${items.join(', ')}`;
  };
  return `${formatTeam(summary.home)} | ${formatTeam(summary.away)}`;
}

export function formatEplLivingCardEmbed(
  match: Pick<CanonicalMatch | TrackedMatchRecord, 'tournamentName' | 'homeName' | 'awayName' | 'scheduledStartUtc'> & {
    leagueCode?: LeagueCode;
  },
  summary: EplMatchSummary,
  stageLabel: string
): EmbedBuilder {
  const branding = getLeagueBranding(match.leagueCode ?? 'epl', match.tournamentName);
  const startText = formatDiscordTimestamp(match.scheduledStartUtc, false);

  const titleSuffix = summary.completed ? 'Final Result' : 'Live Updates';
  const ht =
    summary.home.halfTimeScore !== null && summary.away.halfTimeScore !== null
      ? ` (HT ${summary.home.halfTimeScore}-${summary.away.halfTimeScore})`
      : '';
  let outcomeText: string;
  if (summary.completed) {
    if (summary.home.score === summary.away.score && !summary.home.winner && !summary.away.winner) {
      outcomeText = `Draw — ${summary.home.teamName} ${summary.home.score} - ${summary.away.score} ${summary.away.teamName}${ht}`;
    } else {
      const winnerName = summary.home.winner || summary.home.score > summary.away.score
        ? summary.home.teamName
        : summary.away.teamName;
      outcomeText = `${winnerName} win — ${summary.home.teamName} ${summary.home.score} - ${summary.away.score} ${summary.away.teamName}${ht}`;
    }
  } else {
    outcomeText = `${stageLabel}: ${summary.home.teamName} ${summary.home.score} - ${summary.away.score} ${summary.away.teamName}`;
  }

  const statLines = [
    `${summary.home.abbreviation}: Poss ${summary.home.stats.possessionPct.toFixed(1)}%, Shots ${summary.home.stats.totalShots} (${summary.home.stats.shotsOnTarget} OT), Pass ${summary.home.stats.passPct}%, COR ${summary.home.stats.wonCorners}`,
    `${summary.away.abbreviation}: Poss ${summary.away.stats.possessionPct.toFixed(1)}%, Shots ${summary.away.stats.totalShots} (${summary.away.stats.shotsOnTarget} OT), Pass ${summary.away.stats.passPct}%, COR ${summary.away.stats.wonCorners}`,
  ].join('\n');

  const formationLine = `${summary.home.abbreviation} (${summary.home.formation ?? 'TBD'}) vs ${summary.away.abbreviation} (${summary.away.formation ?? 'TBD'})`;

  return new EmbedBuilder()
    .setColor(branding.color)
    .setAuthor({ name: branding.authorText })
    .setTitle(`${branding.emoji} [${match.tournamentName}] ${match.homeName} vs ${match.awayName} — ${titleSuffix}`)
    .setDescription(
      [
        `**Match Time:** ${startText}`,
        `**Progress:** ${stageLabel}`,
        `**Score:** ||${padSpoilerContent(outcomeText, 48)}||`,
      ].join('\n')
    )
    .addFields(
      {
        name: 'Goalscorers',
        value: `||${padSpoilerContent(formatEplGoalLineForLivingCard(summary), 48)}||`.slice(0, 1024),
      },
      {
        name: 'Team Stats',
        value: `||${padSpoilerContent(statLines, 48)}||`.slice(0, 1024),
      },
      {
        name: 'Formations',
        value: `||${padSpoilerContent(formationLine, 48)}||`,
      }
    )
    .setFooter({ text: 'Tap spoiler bars to reveal scores, or click below for stats & graphs.' });
}

function checkTextForLeaks(label: string, text: string | undefined): void {
  if (!text) {
    return;
  }
  const stripped = text.replace(SPOILER_BLOCK_PATTERN, '');
  if (SCORE_PATTERN.test(stripped)) {
    throw new Error(`Spoiler leak detected in ${label}: score pattern appeared outside ||...||`);
  }
  if (OUTCOME_WORD_PATTERN.test(stripped)) {
    throw new Error(`Spoiler leak detected in ${label}: outcome keyword appeared outside ||...||`);
  }
}

export function assertNoSpoilerLeak(embed: EmbedBuilder): void {
  const data = embed.toJSON();

  if (data.title && NON_EMPTY_SPOILER_PATTERN.test(data.title)) {
    throw new Error('Spoiler tags are not supported in Embed titles');
  }
  if (data.footer?.text && NON_EMPTY_SPOILER_PATTERN.test(data.footer.text)) {
    throw new Error('Spoiler tags are not supported in Embed footers');
  }
  if (data.author?.name && NON_EMPTY_SPOILER_PATTERN.test(data.author.name)) {
    throw new Error('Spoiler tags are not supported in Embed authors');
  }

  checkTextForLeaks('title', data.title);
  checkTextForLeaks('author', data.author?.name);
  checkTextForLeaks('footer', data.footer?.text);

  if (!data.description || !NON_EMPTY_SPOILER_PATTERN.test(data.description)) {
    throw new Error('Final result embed description must contain a non-empty ||...|| spoiler block');
  }
  checkTextForLeaks('description', data.description);

  for (const field of data.fields ?? []) {
    if (NON_EMPTY_SPOILER_PATTERN.test(field.name)) {
      throw new Error('Spoiler tags are not supported in Embed field names');
    }
    checkTextForLeaks(`field.name(${field.name})`, field.name);
    checkTextForLeaks(`field.value(${field.name})`, field.value);
  }
}
