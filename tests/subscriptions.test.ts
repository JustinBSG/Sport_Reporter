import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('DEFAULT_TEAM_CATALOG and SubscriptionRepository', () => {
  const tempDirs: string[] = [];

  afterEach(() => {
    for (const dir of tempDirs.splice(0)) {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  it('seeds all 176 NBA, EPL, LoL, Valorant, and CS2 teams idempotently and matches aliases', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SubscriptionRepository(db);

    expect(repo.seedTeamCatalog(DEFAULT_TEAM_CATALOG)).toBe(176);
    expect(repo.seedTeamCatalog(DEFAULT_TEAM_CATALOG)).toBe(176);

    expect(repo.listCatalogByLeague('nba')).toHaveLength(30);
    expect(repo.listCatalogByLeague('epl')).toHaveLength(20);
    expect(repo.listCatalogByLeague('lol')).toHaveLength(38);
    expect(repo.listCatalogByLeague('valorant')).toHaveLength(48);
    expect(repo.listCatalogByLeague('cs2')).toHaveLength(40);

    // Search capping at Discord's 25-option autocomplete limit
    expect(repo.searchCatalog('nba', '', 100)).toHaveLength(25);
    const team = repo.searchCatalog('nba', 'LAL')[0]!;
    team.aliases.length = 0;
    expect(repo.searchCatalog('nba', 'LAL')[0]?.aliases.length).toBeGreaterThan(0);
    repo.seedTeamCatalog([{ ...team, aliases: ['LAL', 'New alias'] }]);
    expect(repo.searchCatalog('nba', 'new alias')[0]?.displayName).toBe('Los Angeles Lakers');

    expect(repo.findCatalogTeamByQuery('epl', 'Manchester')).toBeNull();

    // Alias lookups across all 3 leagues
    expect(repo.findCatalogTeamByQuery('nba', 'LAL')?.displayName).toBe('Los Angeles Lakers');
    expect(repo.findCatalogTeamByQuery('nba', 'GSW')?.displayName).toBe('Golden State Warriors');
    expect(repo.findCatalogTeamByQuery('epl', 'Man Utd')?.displayName).toBe('Manchester United');
    expect(repo.findCatalogTeamByQuery('epl', 'Spurs')?.displayName).toBe('Tottenham Hotspur');
    expect(repo.findCatalogTeamByQuery('lol', 'HLE')?.displayName).toBe('Hanwha Life Esports');
    expect(repo.findCatalogTeamByQuery('lol', 'GEN')?.displayName).toBe('Gen.G');
    expect(repo.findCatalogTeamByQuery('lol', 'T1')?.displayName).toBe('T1');
    expect(repo.findCatalogTeamByQuery('lol', 'BLG')?.displayName).toBe('Bilibili Gaming');
    expect(repo.findCatalogTeamByQuery('lol', 'G2')?.displayName).toBe('G2 Esports');
    expect(repo.findCatalogTeamByQuery('lol', 'TL')?.displayName).toBe('Team Liquid');
    expect(repo.findCatalogTeamByQuery('lol', 'FNC')?.displayName).toBe('Fnatic');
    expect(repo.findCatalogTeamByQuery('lol', 'TES')?.displayName).toBe('Top Esports');
    expect(repo.findCatalogTeamByQuery('cs2', 'NAVI')?.displayName).toBe('Natus Vincere');
    expect(repo.findCatalogTeamByQuery('cs2', 'VIT')?.displayName).toBe('Vitality');
    expect(repo.findCatalogTeamByQuery('cs2', 'MOUZ')?.displayName).toBe('MOUZ');
    expect(repo.findCatalogTeamByQuery('cs2', 'FURIA')?.displayName).toBe('FURIA');
    expect(repo.findCatalogTeamByQuery('cs2', 'MongolZ')?.displayName).toBe('The MongolZ');

    db.close();
  });

  it('adds, prevents duplicates, searches, lists, removes, and persists subscriptions across restarts', async () => {
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'sport-reporter-subs-'));
    tempDirs.push(tmpDir);
    const dbPath = path.join(tmpDir, 'sport_reporter.db');

    const db = await initDatabase({ dbPath, migrationsDir: MIGRATIONS_DIR });
    const repo = new SubscriptionRepository(db);
    repo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);

    const first = repo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'lol',
      externalTeamId: 't1',
      canonicalName: 'T1',
      addedById: 'user-1',
      addedByName: 'Justin',
    });
    expect(first.created).toBe(true);
    expect(first.subscription.canonicalName).toBe('T1');

    const duplicate = repo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'lol',
      externalTeamId: 't1',
      canonicalName: 'T1',
      addedById: 'user-2',
      addedByName: 'Alex',
    });
    expect(duplicate.created).toBe(false);
    expect(duplicate.subscription.addedByName).toBe('Justin');

    repo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'nba',
      externalTeamId: '13',
      canonicalName: 'Los Angeles Lakers',
      addedById: 'user-2',
      addedByName: 'Alex',
    });

    expect(repo.listSubscriptions('guild-1')).toHaveLength(2);
    expect(repo.listSubscriptions('guild-1', 'lol')).toHaveLength(1);
    expect(repo.searchSubscriptions('guild-1', 'nba', 'LAL')).toHaveLength(1);

    db.close();

    // Re-open DB and confirm persistence + removal
    const reopened = await initDatabase({ dbPath, migrationsDir: MIGRATIONS_DIR });
    const reopenedRepo = new SubscriptionRepository(reopened);

    expect(reopenedRepo.listSubscriptions('guild-1')).toHaveLength(2);
    const removed = reopenedRepo.removeSubscription('guild-1', 'nba', '13');
    expect(removed?.canonicalName).toBe('Los Angeles Lakers');
    expect(reopenedRepo.removeSubscription('guild-1', 'nba', '13')).toBeNull();
    expect(reopenedRepo.listSubscriptions('guild-1')).toHaveLength(1);

    reopened.close();
  });
});
