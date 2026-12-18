// A small key-value store in the browser's IndexedDB: the autosave, the remembered pack and the block list.
// Nothing leaves the computer.
const DB = 'bedrock-structure-editor';
let dbp: Promise<IDBDatabase> | null = null;

function db(): Promise<IDBDatabase> {
  dbp ??= new Promise((res, rej) => {
    const r = indexedDB.open(DB, 1);
    r.onupgradeneeded = () => r.result.createObjectStore('kv');
    r.onsuccess = () => res(r.result);
    r.onerror = () => rej(r.error);
  });
  return dbp;
}

function run<T>(mode: IDBTransactionMode, f: (s: IDBObjectStore) => IDBRequest): Promise<T> {
  return db().then(d => new Promise<T>((res, rej) => {
    const tx = d.transaction('kv', mode);
    const req = f(tx.objectStore('kv'));
    tx.oncomplete = () => res(req.result as T);
    tx.onerror = () => rej(tx.error);
    tx.onabort = () => rej(tx.error);
  }));
}

export const store = {
  get: <T>(key: string) => run<T | undefined>('readonly', s => s.get(key)).catch(() => undefined),
  set: (key: string, value: unknown) => run<void>('readwrite', s => s.put(value, key)),
  del: (key: string) => run<void>('readwrite', s => s.delete(key)),
};
