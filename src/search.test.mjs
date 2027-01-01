import assert from 'node:assert/strict';
import { test } from 'node:test';
import { SearchIndex } from './search.ts';

const entries = [
  { id: 1, kind: 'file', name: 'Budget.PDF', path: 'Planning/Budget.PDF' },
  { id: 2, kind: 'file', name: 'Notes.txt', path: 'Planning/Notes.txt' },
  { id: 3, kind: 'file', name: 'か\u3099.txt', path: 'Drafts/か\u3099.txt' },
];

test('matches filenames and relative paths regardless of case, separator, or Unicode form', () => {
  const index = new SearchIndex();
  index.append(entries);
  assert.deepEqual(index.query('planning\\budget', 'plain'), [entries[0]]);
  assert.deepEqual(index.query('PLANNING', 'plain'), entries.slice(0, 2));
  assert.deepEqual(index.query('が', 'plain'), [entries[2]]);
});

test('shows only the current folder’s children until a recursive search is entered', () => {
  const index = new SearchIndex();
  const planning = {
    id: 4,
    kind: 'directory',
    name: 'Planning',
    path: 'Planning',
  };
  const empty = {
    id: 5,
    kind: 'directory',
    name: 'Empty',
    path: 'Planning/Empty',
  };
  const readme = { id: 6, kind: 'file', name: 'README', path: 'README' };
  const sibling = {
    id: 7,
    kind: 'file',
    name: 'Notes.txt',
    path: 'PlanningOld/Notes.txt',
  };
  const descendant = {
    id: 8,
    kind: 'file',
    name: 'Old Notes.txt',
    path: 'Planning/Archive/Old Notes.txt',
  };
  index.append([readme, planning, empty, sibling, descendant, ...entries]);

  assert.deepEqual(index.query('', 'plain'), [planning, readme]);
  assert.deepEqual(index.query('', 'plain', 'Planning'), [
    empty,
    ...entries.slice(0, 2),
  ]);
  assert.deepEqual(index.query('', 'plain', 'Planning/Empty'), []);
  assert.deepEqual(index.query('notes', 'plain', 'Planning'), [
    entries[1],
    descendant,
  ]);
  assert.deepEqual(index.query('^Notes', 'regex', 'Planning'), [entries[1]]);
});

test('sorts names naturally and dates in either direction with folders first', () => {
  const index = new SearchIndex();
  const folder = {
    id: 1,
    kind: 'directory',
    name: 'Folder',
    path: 'Folder',
    modifiedAt: -1000,
  };
  const file2 = {
    id: 2,
    kind: 'file',
    name: 'file2',
    path: 'file2',
    modifiedAt: 3000,
  };
  const file10 = {
    id: 3,
    kind: 'file',
    name: 'file10',
    path: 'file10',
    modifiedAt: 0,
  };
  const unknown = {
    id: 4,
    kind: 'file',
    name: 'file1',
    path: 'file1',
    modifiedAt: null,
  };
  index.append([file10, file2, unknown, folder]);

  assert.deepEqual(index.query('', 'plain', '', 'name-asc'), [
    folder,
    unknown,
    file2,
    file10,
  ]);
  assert.deepEqual(index.query('', 'plain', '', 'name-desc'), [
    folder,
    file10,
    file2,
    unknown,
  ]);
  assert.deepEqual(index.query('', 'plain', '', 'modified-desc'), [
    folder,
    file2,
    file10,
    unknown,
  ]);
  assert.deepEqual(index.query('file', 'plain', '', 'modified-asc'), [
    file10,
    file2,
    unknown,
  ]);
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

test('selects one latest video per parent before matching or sorting results', () => {
  const file = (id, path, modifiedAt) => ({
    id,
    path,
    name: path.split('/').at(-1),
    kind: 'file',
    modifiedAt,
  });
  const older = file(1, 'Old.mp4', 2);
  const latest = file(2, 'A.MOV', 10);
  const tied = file(3, 'B.m4v', 10);
  const unknown = file(4, 'Unknown.webm', null);
  const nested = file(5, 'Sub/Clip.WebM', null);
  const note = file(6, 'Notes.txt', 25);
  const index = new SearchIndex();
  index.append([older, unknown, tied, nested, note]);
  assert.deepEqual(index.query('Old.mp4', 'plain'), []);
  index.append([latest]);

  assert.deepEqual(index.query('', 'plain', '', 'name-desc'), [note, latest]);
  assert.deepEqual(index.query('', 'plain', 'Sub'), [nested]);
  assert.deepEqual(index.query('webm', 'plain'), [nested]);
  assert.deepEqual(index.query('^B', 'regex'), []);
  const afterDeletion = new SearchIndex();
  afterDeletion.append([older, unknown, tied, nested, note]);
  assert.deepEqual(afterDeletion.query('m4v', 'plain'), [tied]);
});
