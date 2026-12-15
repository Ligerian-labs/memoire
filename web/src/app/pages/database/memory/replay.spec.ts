import { describe, expect, it } from 'vitest';
import { editParts, story } from './replay';

describe('replaying a memory', () => {
  it('keeps the surrounding words and whitespace intact when an edit adds or removes text', () => {
    const before = 'Save the\nnote now.';
    const after = 'Save the\nnew note now.';
    expect(editParts(before, after)).toEqual({
      start: 'Save the\n',
      old: '',
      current: 'new ',
      end: 'note now.',
    });
    expect(editParts(after, before)).toEqual({
      start: 'Save the\n',
      old: 'new ',
      current: '',
      end: 'note now.',
    });
    expect(editParts('', '🍋')).toEqual({ start: '', old: '', current: '🍋', end: '' });
  });

  it('keeps checks with their versions when timestamps are tied and shows a later resolution only once', () => {
    const created_at = '2026-03-01T10:00:00.000Z';
    const review = {
      agent: 'Observer',
      session: 'test',
      principal: 'sample',
      rev: 1,
      created_at,
      evidence: ['Log'],
    };
    const version = {
      rev: 1,
      created_at,
      kind: 'fact',
      scope: 'global',
      title: 'Tea',
      body: '',
      tags: [],
      evidence: [],
      reason: 'remembered',
      author_agent: 'Scout',
      status: 'inferred',
    };
    const steps = story({
      revisions: [
        version,
        { ...version, rev: 2, body: '8 am', reason: 'Add opening time' },
        {
          ...version,
          rev: 3,
          status: 'superseded',
          reason: 'New schedule',
          created_at: '2026-03-03T10:00:00.000Z',
        },
      ],
      confirmations: [{ ...review, counts: false }],
      disputes: [
        {
          ...review,
          reason: 'Missing time',
          resolved_at: '2026-03-02T10:00:00.000Z',
          resolution: 'Added the time',
        },
      ],
    });
    expect(steps.map((s) => s.label)).toEqual([
      'Saved',
      'Confirmed',
      'Disputed',
      'Edited',
      'Resolved',
      'Replaced',
      'Now',
    ]);
  });
});
