// Files to and from the database as hex text. D1 takes and gives bytes as a list of numbers, and for a song of 3 MB
// that alone is more time than a Worker of the free plan may use: the save was cut, and the editor took the cloud for
// away. Written with `unhex(?)` and read with `hex(data)`, it takes an eighth.
const PAIRS = new Uint16Array(256).map((_, i) => {
  const pair = i.toString(16).padStart(2, "0");
  return pair.charCodeAt(0) | (pair.charCodeAt(1) << 8);
});
const VALUE = new Uint8Array(256);
for (const [i, c] of [..."0123456789abcdef"].entries()) VALUE[c.charCodeAt(0)] = VALUE[c.toUpperCase().charCodeAt(0)] = i;

export function toHex(bytes) {
  const out = new Uint16Array(bytes.length);
  for (let i = 0; i < bytes.length; i++) out[i] = PAIRS[bytes[i]];
  return new TextDecoder("latin1").decode(out);
}

// The bytes of `texts`, one after the other.
export function fromHex(...texts) {
  const out = new Uint8Array(texts.reduce((n, t) => n + t.length / 2, 0));
  let at = 0;
  for (const text of texts) {
    const codes = new TextEncoder().encode(text);
    for (let i = 0; i < codes.length; i += 2) out[at++] = (VALUE[codes[i]] << 4) | VALUE[codes[i + 1]];
  }
  return out;
}

// A song's copy whose file went to a blob, in its owner's Drive: its one row says which (`song_backups.data`).
const MARK = "yc-blob:";
export const MARKED = `length(data) = ${MARK.length + 64}`; // in SQL; no song is that small
export const markOf = (hash) => toHex(new TextEncoder().encode(MARK + hash));
export const markedHash = (bytes) => (bytes.length === MARK.length + 64 ? new TextDecoder().decode(bytes).slice(MARK.length) : null);

// A song's rows are of half of D1's 2 MB a value at most, in hex.
export const PIECE = 500_000;
export const songFile = async (env, id) =>
  fromHex(...(await env.DB.prepare("SELECT hex(data) AS data FROM song_chunks WHERE song_id = ? ORDER BY idx").bind(id).all()).results.map((c) => c.data));
