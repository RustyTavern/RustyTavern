// SPDX-License-Identifier: AGPL-3.0-or-later

import { expect, test } from 'vitest';
import { readPackage } from './files';

function file(path: string, text: string, folder: boolean): File {
  const f = new File([text], path.split('/').pop()!);
  Object.defineProperty(f, 'webkitRelativePath', { value: folder ? path : '' });
  return f;
}
const manifest = (main: string) => JSON.stringify({ id: 'x', main });

test('a folder: the manifest nearest the top and the module it names', async () => {
  const files = [file('ext/examples/manifest.json', manifest('no.js'), true), file('ext/dist/main.js', 'code', true), file('ext/main.js', 'wrong', true), file('ext/manifest.json', manifest('./dist/main.js'), true)];
  expect((await readPackage(files)).code).toBe('code');
});

test('picked files go by name', async () => {
  const files = [file('main.js', 'code', false), file('manifest.json', manifest('dist/main.js'), false)];
  expect((await readPackage(files)).code).toBe('code');
});

test('the file for the server goes as base64, with or without a module', async () => {
  const m = (more: object) => JSON.stringify({ id: 'x', server: { file: 'dist/server.wasm' }, ...more });
  const wasm = file('ext/dist/server.wasm', '\0asm', true);
  const both = [file('ext/manifest.json', m({ main: 'main.js' }), true), file('ext/main.js', 'code', true), wasm];
  expect(await readPackage(both)).toMatchObject({ code: 'code', server: btoa('\0asm') });
  expect(await readPackage([file('ext/manifest.json', m({}), true), wasm])).toMatchObject({ code: '', server: btoa('\0asm') });
  await expect(readPackage([file('ext/manifest.json', m({}), true)])).rejects.toThrow('dist/server.wasm');
});

test('what is missing is named', async () => {
  await expect(readPackage([file('main.js', '', false)])).rejects.toThrow('no manifest.json');
  await expect(readPackage([file('manifest.json', '{', false)])).rejects.toThrow('not valid JSON');
  await expect(readPackage([file('manifest.json', manifest('main.js'), false)])).rejects.toThrow('main.js');
});
