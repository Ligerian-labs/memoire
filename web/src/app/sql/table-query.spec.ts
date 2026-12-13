import { Lens, emptyFilter } from '../ui/results/lens';
import { tableQuery } from './table-query';

describe('Table read drafts', () => {
  it('quotes schema identifiers and binds cell values, including nulls and i64s', () => {
    const lens = new Lens();
    const big = { type: 'integer' as const, value: '9223372036854775807' };
    lens.setFilter({ ...emptyFilter(0), include: [null, big], exclude: ['not sql'] });
    lens.setFilter({ ...emptyFilter(1), contains: '?1', min: '0' });
    lens.sort(0, false);
    const draft = tableQuery(
      'a"table',
      [
        { name: 'a"b', decltype: null },
        { name: 'z', decltype: null },
      ],
      lens,
    );
    expect(draft.sql).toContain('FROM "a""table"');
    expect(draft.sql).toContain('+"a""b" COLLATE BINARY IS ?1');
    expect(draft.sql).toContain('ORDER BY "a""b" COLLATE BINARY ASC');
    expect(draft.sql).not.toContain('not sql');
    expect(JSON.parse(draft.params)).toEqual([null, big, 'not sql', '?1', '0']);
  });
});
