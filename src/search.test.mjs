import assert from 'node:assert/strict';
import { test } from 'node:test';
import { SearchIndex } from './search.ts';

const entries = [
  { id: 1, name: 'Budget.PDF', path: 'Planning/Budget.PDF' },
  { id: 2, name: 'Notes.txt', path: 'Planning/Notes.txt' },
  { id: 3, name: 'か\u3099.txt', path: 'Drafts/か\u3099.txt' },
];

test('matches filenames and relative paths regardless of case, separator, or Unicode form', () => {
  const index = new SearchIndex();
  index.append(entries);
  assert.deepEqual(index.query('planning\\budget', 'plain'), [entries[0]]);
  assert.deepEqual(index.query('PLANNING', 'plain'), entries.slice(0, 2));
  assert.deepEqual(index.query('が', 'plain'), [entries[2]]);
});

test('uses JavaScript regular expressions on filenames and incorporates new scan batches', () => {
  const index = new SearchIndex();
  index.append(entries.slice(0, 1));
  assert.deepEqual(index.query('^Notes', 'regex'), []);
  index.append(entries.slice(1));
  assert.deepEqual(index.query('^Notes', 'regex'), [entries[1]]);
  assert.deepEqual(index.query('Planning', 'regex'), []);
  assert.throws(() => index.query('[', 'regex'), SyntaxError);
});
