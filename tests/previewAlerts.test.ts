import { Routes } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import {
  buildSampleEmbeds,
  parsePreviewArgs,
  sendPreviewEmbeds,
  type RestPoster,
} from '../src/scripts/previewAlerts.js';

describe('previewAlerts CLI helpers', () => {
  it('parses league and dry-run flags while preserving send-by-default behavior', () => {
    expect(parsePreviewArgs(['nba'])).toEqual({ target: 'nba', league: 'nba', dryRun: false });
    expect(parsePreviewArgs(['epl', 'send'])).toEqual({ target: 'epl', league: 'epl', dryRun: false });
    expect(parsePreviewArgs(['lol'])).toEqual({ target: 'lol', league: 'lol', dryRun: false });
    expect(parsePreviewArgs(['worlds'])).toEqual({ target: 'worlds', league: 'lol', dryRun: false });
    expect(parsePreviewArgs(['ewc'])).toEqual({ target: 'ewc', league: 'lol', dryRun: false });
    expect(parsePreviewArgs(['nba', 'dry-run'])).toEqual({
      target: 'nba',
      league: 'nba',
      dryRun: true,
    });
    expect(parsePreviewArgs(['--league', 'epl', '--dry-run'])).toEqual({
      target: 'epl',
      league: 'epl',
      dryRun: true,
    });
  });

  it('builds spoiler-safe LoL preview embeds from Riot fixtures', async () => {
    const { preGameEmbed, finalEmbed } = await buildSampleEmbeds('lol');
    expect(preGameEmbed.toJSON().title).toContain('T1 vs Gen.G Esports');
    expect(finalEmbed.toJSON().description).toContain(
      '||Winner: KIWOOM DRX — HANJIN BRION 1 - 2 KIWOOM DRX||'
    );

    const worlds = await buildSampleEmbeds('worlds');
    expect(worlds.preGameEmbed.toJSON().title).toBe(
      '[Worlds — Semifinals (BO5)] Bilibili Gaming vs T1 — Pre-Game'
    );
    expect(worlds.finalEmbed.toJSON().title).toBe(
      '[Worlds — Semifinals (BO5)] Bilibili Gaming vs T1 — Final Result'
    );
    expect(worlds.finalEmbed.toJSON().description).toContain(
      '||Winner: T1 — Bilibili Gaming 2 - 3 T1||'
    );

    const ewc = await buildSampleEmbeds('ewc');
    expect(ewc.preGameEmbed.toJSON().title).toBe(
      '[Esports World Cup 2026 — Semifinals (BO3)] T1 vs G2 Esports — Pre-Game'
    );
    expect(ewc.finalEmbed.toJSON().title).toBe(
      '[Esports World Cup 2026 — Semifinals (BO3)] T1 vs G2 Esports — Final Result'
    );
    expect(ewc.finalEmbed.toJSON().description).toContain(
      '||Winner: T1 — T1 2 - 1 G2 Esports||'
    );
  });

  it('posts both pre-game and spoiler-safe final embeds via stateless Discord REST', async () => {
    const { preGameEmbed, finalEmbed } = await buildSampleEmbeds('nba');
    const post = vi.fn(async () => ({ id: 'msg-1' }));
    const rest: RestPoster = { post };

    await sendPreviewEmbeds(rest, 'chan-123', preGameEmbed, finalEmbed);

    expect(post).toHaveBeenCalledTimes(2);
    expect(post).toHaveBeenNthCalledWith(1, Routes.channelMessages('chan-123'), {
      body: { embeds: [preGameEmbed.toJSON()] },
    });
    expect(post).toHaveBeenNthCalledWith(2, Routes.channelMessages('chan-123'), {
      body: { embeds: [finalEmbed.toJSON()] },
    });
  });
});
