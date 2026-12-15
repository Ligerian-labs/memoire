import { describe, expect, it } from 'vitest';
import { relationLabel, scopeLabel, statusLabel } from './language';

describe('reading a memory', () => {
  it('keeps the direction of a reason and its effect', () => {
    const edge = {
      src: 'decision',
      dst: 'observation',
      relation: 'caused_by',
      score: 1,
      origin: 'explicit',
    };
    expect(relationLabel(edge, true)).toBe('Caused by');
    expect(relationLabel(edge, false)).toBe('Led to');
    expect(relationLabel({ ...edge, relation: 'custom_link' }, false)).toBe('← custom link');
  });
  it('explains statuses without treating an unknown status as confirmed', () => {
    expect(statusLabel('inferred')).toBe('Unverified');
    expect(statusLabel('superseded')).toBe('Replaced');
    expect(statusLabel('unknown')).toBe('unknown');
    expect(scopeLabel('global')).toBe('All projects');
    expect(scopeLabel('project:github.com/demo/work')).toBe('demo/work');
  });
});
