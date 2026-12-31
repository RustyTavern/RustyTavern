// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Windows does not start a program when a library it loads is missing. Windows
// comes without Microsoft's Visual C++ runtime, which our programs need (#1168),
// and a build machine cannot show that, because it has the runtime installed.
//
//   node scripts/windows-libraries.mjs add FOLDER     put the runtime next to each program that needs it
//   node scripts/windows-libraries.mjs check FOLDER   fail when a program needs a library that is
//                                                     neither next to it nor part of Windows
//
// FOLDER is an unpacked release. `add` runs on Windows and takes the files from
// Visual Studio's folder of files that may be passed on with a program.

import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, readdirSync, readFileSync, realpathSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

// What our programs load and every Windows 10 and 11 has. Before adding a name,
// look for the file on a Windows with nothing else installed (#1164). A build
// machine has more than users do.
const WINDOWS = new Set(
<<<<<<< HEAD
  `advapi32 bcrypt bcryptprimitives combase comctl32 crypt32 d3d11 dbghelp dwmapi gdi32 imm32
=======
  `advapi32 bcrypt bcryptprimitives combase comctl32 crypt32 d3d11 d3d9 dbghelp dwmapi dxgi gdi32 imm32
>>>>>>> merge-up/0.5
   iphlpapi kernel32 msimg32 ntdll ole32 oleaut32 opengl32 shell32 shlwapi user32 userenv uxtheme
   ws2_32 api-ms-win-core-synch-l1-2-0 api-ms-win-core-winrt-error-l1-1-0`
    .split(/\s+/)
    .map((name) => `${name}.dll`),
);
// The C runtime (UCRT) is part of Windows. Other api-ms-win names are listed
// one by one above, because some exist only in newer versions of Windows.
const fromWindows = (name) => WINDOWS.has(name) || /^api-ms-win-crt-[a-z]+-l1-1-0\.dll$/.test(name);

/** Where the header of a program or library starts. */
function header(bytes) {
  const pe = bytes.length > 0x40 && bytes.toString('latin1', 0, 2) === 'MZ' ? bytes.readUInt32LE(0x3c) : -1;
  if (pe < 0 || bytes.toString('latin1', pe, pe + 4) !== 'PE\0\0') throw new Error('not a Windows program');
  return pe;
}

/** The libraries that a program or library loads, in lower case. */
export function loads(bytes) {
  const pe = header(bytes);
  const sections = bytes.readUInt16LE(pe + 6);
  const optional = pe + 24;
  if (bytes.readUInt16LE(optional) !== 0x20b) throw new Error('not a 64-bit Windows program');
  const table = optional + bytes.readUInt16LE(pe + 20);

  const at = (address) => {
    for (let s = table; s < table + sections * 40; s += 40) {
      const start = bytes.readUInt32LE(s + 12);
      if (address >= start && address < start + bytes.readUInt32LE(s + 16)) {
        return address - start + bytes.readUInt32LE(s + 20);
      }
    }
    throw new Error(`nothing at address ${address}`);
  };
  const found = new Set();
  // Directory 1 lists what is loaded at the start, 13 what is loaded at first use.
  for (const [directory, size, name] of [[1, 20, 12], [13, 32, 4]]) {
    if (directory >= bytes.readUInt32LE(optional + 108)) continue;
    const address = bytes.readUInt32LE(optional + 112 + directory * 8);
    if (address === 0) continue;
    for (let entry = at(address); bytes.readUInt32LE(entry + name) !== 0; entry += size) {
      const text = at(bytes.readUInt32LE(entry + name));
      found.add(bytes.toString('latin1', text, bytes.indexOf(0, text)).toLowerCase());
    }
  }
  return [...found].sort();
}

/**
 * The libraries that programs need and Windows does not have, with those that
 * these need in turn. `find` gives the path of a library by its name, or nothing.
 */
export function needed(program, find) {
  const have = new Map();
  const missing = new Set();
  const read = (path) => {
    for (const name of loads(readFileSync(path))) {
      if (fromWindows(name) || have.has(name) || missing.has(name)) continue;
      const file = find(name);
      if (!file) {
        missing.add(name);
        continue;
      }
      have.set(name, file);
      read(file);
    }
  };
  read(program);
  return { have, missing: [...missing] };
}

/** Finds a file in a folder whatever the case of its name, as Windows does. */
export function finder(folder) {
  const files = new Map(readdirSync(folder).map((name) => [name.toLowerCase(), join(folder, name)]));
  return (name) => files.get(name);
}

/** Also the libraries: a program can load one later, by its name. */
function programs(folder) {
  const found = readdirSync(folder, { recursive: true })
    .filter((name) => /\.(exe|dll)$/i.test(name))
    .map((name) => join(folder, name));
  if (!found.some((name) => /\.exe$/i.test(name))) throw new Error(`no programs in ${folder}`);
  return found;
}

/** Says what is missing, one line for each program. An empty list is good. */
export function check(folder) {
  return programs(folder).flatMap((program) => {
    const { missing } = needed(program, finder(dirname(program)));
    const name = relative(folder, program);
    return missing.length ? [`${name} needs ${missing.join(', ')}, which Windows does not come with`] : [];
  });
}

/**
 * The programs that were linked by a newer Visual C++ than `version`, such as
 * 14.52.37025. Microsoft only supports a runtime that is at least as new. The
 * release workflow on main builds and packs on different machines.
 */
export function newerThan(folder, version) {
  const [major, minor] = version.split('.').map(Number);
  return programs(folder).filter((program) => {
    const bytes = readFileSync(program);
    const linker = header(bytes) + 26;
    return bytes[linker] > major || (bytes[linker] === major && bytes[linker + 1] > minor);
  });
}

/** Copies what is missing from `runtime` next to each program. */
export function add(folder, runtime) {
  const from = finder(runtime);
  const added = [];
  for (const program of programs(folder)) {
    const here = finder(dirname(program));
    for (const [name, file] of needed(program, (library) => here(library) ?? from(library)).have) {
      if (here(name)) continue;
      copyFileSync(file, join(dirname(program), name));
      added.push(relative(folder, join(dirname(program), name)));
    }
  }
  return added;
}

/** Visual Studio's newest runtime: its version and its folder. */
function newestRuntime() {
  const vswhere = join(process.env['ProgramFiles(x86)'], 'Microsoft Visual Studio/Installer/vswhere.exe');
  const args = ['-latest', '-products', '*', '-requires', 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64'];
  const studio = execFileSync(vswhere, [...args, '-property', 'installationPath'], { encoding: 'utf8' }).trim();
  if (!studio) throw new Error('found no Visual Studio with the C++ tools');
  const file = join(studio, 'VC/Auxiliary/Build/Microsoft.VCRedistVersion.default.txt');
  const version = readFileSync(file, 'utf8').trim();
  const redist = join(studio, 'VC/Redist/MSVC', version, 'x64');
  const name = existsSync(redist) && readdirSync(redist).find((entry) => /^Microsoft\.VC\d+\.CRT$/.test(entry));
  if (!name) throw new Error(`the Visual C++ runtime is not in ${redist}`);
  return { version, runtime: join(redist, name) };
}

function main([command, folder]) {
  if (!folder || !['add', 'check'].includes(command)) {
    console.error('usage: node scripts/windows-libraries.mjs add|check FOLDER');
    return 2;
  }
  if (command === 'add') {
    const { version, runtime } = newestRuntime();
    console.log(`Visual C++ runtime: ${runtime}`);
    const newer = newerThan(folder, version);
    if (newer.length) {
      console.error(`::error::${newer.join(', ')} was built with a newer Visual C++ than the runtime ${version}`);
      return 1;
    }
    for (const file of add(folder, runtime)) console.log(`added ${file}`);
  }
  const problems = check(folder);
  for (const problem of problems) console.error(`::error::${problem}`);
  if (problems.length === 0) console.log('The programs need nothing that Windows does not come with.');
  return problems.length ? 1 : 0;
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2));
}
