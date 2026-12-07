// SPDX-License-Identifier: MIT OR Apache-2.0
import { describe, expect, it } from 'vitest';
import { parseIceServers } from '../../src/lib/iceConfig';

describe('parseIceServers', () => {
  it('empty text means no extra servers, with no error', () => {
    expect(parseIceServers('')).toEqual({ servers: [] });
    expect(parseIceServers('   \n')).toEqual({ servers: [] });
  });

  it('accepts a STUN server without credentials', () => {
    const r = parseIceServers('[{"urls":"stun:stun.example.net:3478"}]');
    expect(r.error).toBeUndefined();
    expect(r.servers).toEqual([{ urls: ['stun:stun.example.net:3478'] }]);
  });

  it('accepts a TURN server with a username and credential, and a list of URLs', () => {
    const r = parseIceServers(
      JSON.stringify([
        {
          urls: ['turn:turn.example.net:3478', 'turns:turn.example.net:5349'],
          username: 'family',
          credential: 'secret',
        },
      ]),
    );
    expect(r.error).toBeUndefined();
    expect(r.servers).toEqual([
      {
        urls: ['turn:turn.example.net:3478', 'turns:turn.example.net:5349'],
        username: 'family',
        credential: 'secret',
      },
    ]);
  });

  it('rejects text that is not JSON', () => {
    expect(parseIceServers('turn:x').error).toBe('Not valid JSON.');
  });

  it('rejects a JSON value that is not an array', () => {
    expect(parseIceServers('{"urls":"stun:a"}').error).toBe('Expected a JSON array.');
  });

  it('rejects a URL with another scheme', () => {
    const r = parseIceServers('[{"urls":"https://example.net"}]');
    expect(r.error).toMatch(/not stun:, turn: or turns:/);
    expect(r.servers).toEqual([]);
  });

  it('rejects a TURN server without credentials', () => {
    const r = parseIceServers('[{"urls":"turn:turn.example.net:3478"}]');
    expect(r.error).toMatch(/needs a username and credential/);
  });

  it('rejects a non-text credential', () => {
    const r = parseIceServers('[{"urls":"stun:a","credential":5}]');
    expect(r.error).toMatch(/non-text credential/);
  });

  it('rejects an entry with no urls', () => {
    expect(parseIceServers('[{"username":"x"}]').error).toMatch(/needs a "urls"/);
  });

  it('reports the entry number that is wrong', () => {
    const r = parseIceServers('[{"urls":"stun:a"}, 7]');
    expect(r.error).toBe('Entry 2 is not an object.');
  });
});
