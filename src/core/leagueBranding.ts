import type { LeagueCode } from '../domain/types.js';
import { NEUTRAL_EMBED_COLOR } from '../discord/onboarding.js';

export interface LeagueBranding {
  leagueCode: LeagueCode | null;
  emoji: string;
  sportLabel: string;
  leagueLabel: string;
  color: number;
  authorText: string;
  newsAuthorText: string;
}

export const LEAGUE_BRANDING: Record<LeagueCode, LeagueBranding> = {
  nba: {
    leagueCode: 'nba',
    emoji: '🏀',
    sportLabel: 'Basketball',
    leagueLabel: 'NBA',
    color: 0xe85d04,
    authorText: '🏀 NBA • Basketball',
    newsAuthorText: '🏀 NBA NEWS • Basketball',
  },
  epl: {
    leagueCode: 'epl',
    emoji: '⚽',
    sportLabel: 'Football',
    leagueLabel: 'English Premier League',
    color: 0x7c3aed,
    authorText: '⚽ English Premier League • Football',
    newsAuthorText: '⚽ EPL NEWS • Football',
  },
  lol: {
    leagueCode: 'lol',
    emoji: '🎮',
    sportLabel: 'Esports',
    leagueLabel: 'LoL Esports',
    color: 0x0ea5e9,
    authorText: '🎮 LoL Esports • Esports',
    newsAuthorText: '🎮 LOL ESPORTS NEWS • Esports',
  },
  valorant: {
    leagueCode: 'valorant',
    emoji: '🎯',
    sportLabel: 'Esports',
    leagueLabel: 'Valorant Esports',
    color: 0xff4655,
    authorText: '🎯 Valorant Esports • Esports',
    newsAuthorText: '🎯 VALORANT ESPORTS NEWS • Esports',
  },
  cs2: {
    leagueCode: 'cs2',
    emoji: '💥',
    sportLabel: 'Esports',
    leagueLabel: 'CS2 Esports',
    color: 0xde9b35,
    authorText: '💥 CS2 Esports • Esports',
    newsAuthorText: '💥 CS2 ESPORTS NEWS • Esports',
  },
};

const FALLBACK_BRANDING: LeagueBranding = {
  leagueCode: null,
  emoji: '🏅',
  sportLabel: 'Sports',
  leagueLabel: 'Sports',
  color: NEUTRAL_EMBED_COLOR,
  authorText: '🏅 Sport Reporter',
  newsAuthorText: '📰 SPORTS NEWS',
};

export function inferLeagueCode(
  leagueCode: LeagueCode | undefined,
  tournamentName: string
): LeagueCode | null {
  if (leagueCode) {
    return leagueCode;
  }
  const lower = tournamentName.toLowerCase();
  if (lower.includes('nba')) {
    return 'nba';
  }
  if (
    lower.includes('premier league') ||
    lower.includes('champions league') ||
    lower.includes('fa cup') ||
    lower.includes('carabao cup') ||
    lower.includes('efl cup') ||
    /\bepl\b/.test(lower)
  ) {
    return 'epl';
  }
  if (
    /\b(cs2|csgo|counter-strike|pgl major|pgl|iem|intel extreme masters|esl pro league|blast|starladder|fissure|thunderpick|yalla compass)\b/.test(
      lower
    )
  ) {
    return 'cs2';
  }
  if (/\b(vct|valorant|masters|champions|lock\/\/in|sen city)\b/.test(lower)) {
    return 'valorant';
  }
  if (/\b(lck|worlds|msi|first stand|ewc|esports world cup|kespa|lol)\b/.test(lower)) {
    return 'lol';
  }
  return null;
}

export function getLeagueBranding(
  leagueCode: LeagueCode | undefined,
  tournamentName = ''
): LeagueBranding {
  const resolved = inferLeagueCode(leagueCode, tournamentName);
  return resolved ? LEAGUE_BRANDING[resolved] : FALLBACK_BRANDING;
}
