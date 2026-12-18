// Unpacks the core's lookup tables that travel inside the page. main.ts imports this first,
// so the tables are in place before the core's modules run.
import { gunzipSync } from 'fflate';
import dataUrl from './web-data.json.gz?inline';

const b64 = dataUrl.slice(dataUrl.indexOf(',') + 1);
const gz = Uint8Array.from(atob(b64), c => c.charCodeAt(0));
(globalThis as any).__SC_DATA__ = JSON.parse(new TextDecoder().decode(gunzipSync(gz)));
