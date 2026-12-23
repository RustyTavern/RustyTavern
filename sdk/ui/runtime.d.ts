// SPDX-License-Identifier: MIT OR Apache-2.0
export function start(port: MessagePort, info: { id: string; version: string; sdk: string }, load: () => Promise<{ default?: unknown }>): void;
