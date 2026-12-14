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
    expect(parsePreviewArgs(['nba'])).toEqual({ league: 'nba', dryRun: false });
    expect(parsePreviewArgs(['epl', 'send'])).toEqual({ league: 'epl', dryRun: false });
    expect(parsePreviewArgs(['lol'])).toEqual({ league: 'lol', dryRun: false });
    expect(parsePreviewArgs(['nba', 'dry-run'])).toEqual({ league: 'nba', dryRun: true });
    expect(parsePreviewArgs(['--league', 'epl', '--dry-run'])).toEqual({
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
