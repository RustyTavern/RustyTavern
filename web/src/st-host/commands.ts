// SPDX-License-Identifier: AGPL-3.0-or-later
// Slash commands and tools. An extension adds them in SillyTavern's way; the
// app lists them and calls back through the port.

import { call, fault, send } from './port';
import { toastr } from './popup';
import { soon } from './save';

type Named = Record<string, unknown>;

interface CommandProps {
  name: string;
  aliases?: string[];
  callback: (named: Named, value: string) => unknown;
  helpString?: string;
  returns?: string;
  namedArgumentList?: SlashCommandNamedArgument[];
  unnamedArgumentList?: SlashCommandArgument[];
}

class Props {
  static fromProps<T extends object>(this: new () => T, props: Partial<T>): T {
    return Object.assign(new this(), props);
  }
}

export class SlashCommand extends Props implements CommandProps {
  name = '';
  aliases: string[] = [];
  callback: CommandProps['callback'] = () => '';
  helpString = '';
  returns = '';
  namedArgumentList: SlashCommandNamedArgument[] = [];
  unnamedArgumentList: SlashCommandArgument[] = [];
}

export class SlashCommandArgument extends Props {
  description = '';
  typeList: string[] = [];
  isRequired = false;
  acceptsMultiple = false;
  defaultValue: string | null = null;
}

export class SlashCommandNamedArgument extends SlashCommandArgument {
  name = '';
  aliasList: string[] = [];
}

export const ARGUMENT_TYPE = {
  STRING: 'string',
  NUMBER: 'number',
  RANGE: 'range',
  BOOLEAN: 'bool',
  VARIABLE_NAME: 'varname',
  CLOSURE: 'closure',
  SUBCOMMAND: 'subcommand',
  LIST: 'list',
  DICTIONARY: 'dictionary',
};

/** Lists of values to choose from, which the app's command list does not show. */
export const commonEnumProviders = { boolean: () => () => [] };
export const enumIcons = {};
export const enumTypes = {};
export class SlashCommandEnumValue {
  constructor(
    readonly value: string,
    readonly description: string | null = null,
  ) {}
}

/** By name and alias. `/echo` is there because extensions call it for toasts. */
const commands: Record<string, SlashCommand> = Object.assign(Object.create(null) as object, {
  echo: SlashCommand.fromProps({
    name: 'echo',
    callback: (named: Named, value: string) => {
      const kind = named.severity === 'error' || named.severity === 'warning' ? named.severity : 'info';
      toastr[kind](value);
      return value;
    },
  }),
});

const plain = (html: string) => new DOMParser().parseFromString(html, 'text/html').body.textContent!.trim();

export class SlashCommandParser {
  static commands = commands;

  static addCommandObject(props: CommandProps): void {
    const c = props instanceof SlashCommand ? props : SlashCommand.fromProps(props);
    for (const name of [c.name, ...c.aliases]) commands[name] = c;
    const takes = c.unnamedArgumentList[0]?.description;
    send('st.command', {
      name: c.name,
      aliases: c.aliases,
      help: plain(c.helpString).slice(0, 200) || c.name,
      named: c.namedArgumentList.map((a) => a.name),
      ...(takes === undefined ? {} : { argName: plain(takes).slice(0, 40) || 'text' }),
    });
  }
}

/** `quiet=true 2d6` as the callback wants it. */
export function parseArgs(c: SlashCommand, text: string): [Named, string] {
  const names = new Set(c.namedArgumentList.flatMap((a) => [a.name, ...a.aliasList]));
  const named: Named = {};
  let rest = text.trim();
  for (;;) {
    const m = /^([\w-]+)=(?:"([^"]*)"|(\S*))\s*/.exec(rest);
    if (!m || !names.has(m[1]!)) return [named, rest];
    named[m[1]!] = m[2] ?? m[3] ?? '';
    rest = rest.slice(m[0].length);
  }
}

export async function runCommand(name: string, text: string): Promise<void> {
  const c = commands[name];
  if (c) await c.callback(...parseArgs(c, text));
}

// ---- tools -----------------------------------------------------------------

export interface FunctionTool {
  name: string;
  displayName?: string;
  description: string;
  parameters: object;
  action: (args: unknown) => unknown;
}

const tools = new Map<string, FunctionTool>();

const saveTools = soon(
  () =>
    void call('st.tools', {
      tools: [...tools.values()].map((t) => ({ name: t.name, label: t.displayName ?? '', description: t.description, parameters: JSON.parse(JSON.stringify(t.parameters)) as object })),
    }).catch((e: Error) => console.error(e.message)),
  50,
);

export function registerFunctionTool(t: FunctionTool): void {
  tools.set(t.name, t);
  saveTools();
}

export function unregisterFunctionTool(name: string): void {
  tools.delete(name);
  saveTools();
}

export async function runTool(name: string, args: unknown): Promise<string> {
  const t = tools.get(name);
  if (!t) throw fault(`there is no tool ${name}`);
  const out = await t.action(args);
  return typeof out === 'string' ? out : (JSON.stringify(out) ?? '');
}
