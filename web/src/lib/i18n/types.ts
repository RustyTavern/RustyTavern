// SPDX-License-Identifier: AGPL-3.0-or-later
// Types for the string catalog (docs/i18n.md). Keys and their params are
// derived from the English catalog, so a wrong key or a missing param is a
// compile error, not a blank label at runtime.

import type { en } from './en';

export const PLURAL_FORMS = ['zero', 'one', 'two', 'few', 'many', 'other'] as const;
export type PluralForm = (typeof PLURAL_FORMS)[number];

/** A message that depends on a count. `other` is the form every language has. */
export type Plural = { readonly other: string } & { readonly [F in Exclude<PluralForm, 'other'>]?: string };
export type Message = string | Plural;
export interface Tree {
  readonly [key: string]: Message | Tree;
}

/** The shape another locale must have: any subset of the English catalog. */
export type DeepPartial<T> = { readonly [K in keyof T]?: T[K] extends Message ? Message : DeepPartial<T[K]> };

export type Leaves<T, P extends string = ''> = {
  [K in keyof T & string]: T[K] extends Message ? `${P}${K}` : Leaves<T[K], `${P}${K}.`>;
}[keyof T & string];

type At<T, K extends string> = K extends `${infer H}.${infer R}`
  ? H extends keyof T
    ? At<T[H], R>
    : never
  : K extends keyof T
    ? T[K]
    : never;

type Names<S> = S extends `${string}{${infer P}}${infer R}` ? P | Names<R> : never;

type ParamNames<M> = M extends string ? Names<M> : M extends Plural ? Names<M[keyof M]> | 'count' : never;

/** The params argument for key K of catalog C: absent when the message takes none. */
export type ArgsIn<C, K extends string> = [ParamNames<At<C, K>>] extends [never]
  ? []
  : [params: { [P in ParamNames<At<C, K>>]: P extends 'count' ? number : string | number }];

export type Catalog = typeof en;
export type Key = Leaves<Catalog>;
export type Args<K extends Key> = ArgsIn<Catalog, K>;
export type ParamsOf<K extends Key> = ParamNames<At<Catalog, K>>;

/** A key whose message takes no params, for label maps that call `t(entry.label)`. */
export type PlainKey = { [K in Key]: Args<K> extends [] ? K : never }[Key];
