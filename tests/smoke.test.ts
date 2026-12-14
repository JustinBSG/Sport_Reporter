import { describe, expect, it } from 'vitest';
import { getHelloWorld } from '../src/index.js';

describe('Sport Reporter framework bootstrap', () => {
  it('returns the Hello World payload with Discord.js and SQLite versions', () => {
    const payload = getHelloWorld();

    expect(payload.message).toBe('Hello World from Sport Reporter!');
    expect(payload.discordJsVersion).toMatch(/^\d+\.\d+\.\d+/);
    expect(payload.sqliteVersion).toMatch(/^\d+\.\d+\.\d+/);
  });
});
