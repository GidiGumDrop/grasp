export function skipFlags(tokens: string[], start: number, valueFlags: Set<string>): number {
  let i = start;
  while (i < tokens.length) {
    const a = tokens[i];
    if (a === '--') return i + 1;
    if (a.startsWith('-')) { i += valueFlags.has(a) ? 2 : 1; continue; }
    break;
  }
  return i;
}
export function countWords(s: string): number {
  const parts = s.trim().split(/\s+/);
  return parts.filter(Boolean).length;
}
