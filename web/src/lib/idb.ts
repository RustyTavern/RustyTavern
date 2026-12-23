// SPDX-License-Identifier: AGPL-3.0-or-later
// A tiny key-value layer over IndexedDB for what must survive the browser
// being killed: unsent drafts, the op queue, the event cursor. When
// IndexedDB is unavailable (private mode in some browsers) it falls back to
// memory, so the app still works and only loses that safety net.

const DB_NAME = 'rustytavern';
const VERSION = 1;
export type StoreName = 'drafts' | 'ops' | 'meta';
const STORES: StoreName[] = ['drafts', 'ops', 'meta'];

let dbPromise: Promise<IDBDatabase | null> | null = null;
const memory = new Map<string, Map<string, unknown>>();

function open(): Promise<IDBDatabase | null> {
  if (dbPromise) return dbPromise;
  dbPromise = new Promise((resolve) => {
    if (typeof indexedDB === 'undefined') return resolve(null);
    let req: IDBOpenDBRequest;
    try {
      req = indexedDB.open(DB_NAME, VERSION);
    } catch {
      return resolve(null);
    }
    req.onupgradeneeded = () => {
      for (const s of STORES) if (!req.result.objectStoreNames.contains(s)) req.result.createObjectStore(s);
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => resolve(null);
    req.onblocked = () => resolve(null);
  });
  return dbPromise;
}

function mem(store: StoreName): Map<string, unknown> {
  let m = memory.get(store);
  if (!m) memory.set(store, (m = new Map()));
  return m;
}

function done<T>(req: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

export async function get<T>(store: StoreName, key: string): Promise<T | undefined> {
  const db = await open();
  if (!db) return mem(store).get(key) as T | undefined;
  return done(db.transaction(store).objectStore(store).get(key)) as Promise<T | undefined>;
}

export async function put(store: StoreName, key: string, value: unknown): Promise<void> {
  const db = await open();
  if (!db) {
    mem(store).set(key, value);
    return;
  }
  const tx = db.transaction(store, 'readwrite');
  tx.objectStore(store).put(value, key);
  await new Promise<void>((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error);
  });
}

/**
 * Reads and changes one entry in a single transaction, so two tabs never act
 * on the same copy. `fn` gets the stored value and returns the new one;
 * undefined removes the entry. Resolves the value from before.
 */
export async function update<T>(store: StoreName, key: string, fn: (cur: T | undefined) => T | undefined): Promise<T | undefined> {
  const db = await open();
  if (!db) {
    const m = mem(store);
    const cur = m.get(key) as T | undefined;
    const next = fn(cur);
    if (next === undefined) m.delete(key);
    else m.set(key, next);
    return cur;
  }
  const tx = db.transaction(store, 'readwrite');
  const os = tx.objectStore(store);
  let cur: T | undefined;
  await new Promise<void>((resolve, reject) => {
    const req = os.get(key);
    req.onsuccess = () => {
      cur = req.result as T | undefined;
      const next = fn(cur);
      if (next !== undefined) os.put(next, key);
      else if (cur !== undefined) os.delete(key);
    };
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error);
  });
  return cur;
}

export async function del(store: StoreName, key: string): Promise<void> {
  const db = await open();
  if (!db) {
    mem(store).delete(key);
    return;
  }
  const tx = db.transaction(store, 'readwrite');
  tx.objectStore(store).delete(key);
  await new Promise<void>((resolve) => {
    tx.oncomplete = () => resolve();
    tx.onerror = () => resolve();
  });
}

export async function all<T>(store: StoreName): Promise<[string, T][]> {
  const db = await open();
  if (!db) return [...mem(store).entries()] as [string, T][];
  const os = db.transaction(store).objectStore(store);
  const [keys, values] = await Promise.all([done(os.getAllKeys()), done(os.getAll())]);
  return keys.map((k, i) => [String(k), values[i] as T]);
}

/** For tests: forget the open handle so a fresh fake database is used. */
export function resetForTests(): void {
  dbPromise = null;
  memory.clear();
}
