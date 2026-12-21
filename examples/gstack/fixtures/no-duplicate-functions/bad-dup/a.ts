export function skipFlagsA(tokens: string[], start: number, valueFlags: Set<string>): number {
  let i = start;
  while (i < tokens.length) {
    const a = tokens[i];
    if (a === '--') {
      return i + 1;
    }
    if (a.startsWith('-')) {
      i += valueFlags.has(a) ? 2 : 1;
      continue;
    }
    break;
  }
  return i;
}
export function skipFlagsB(tokens: string[], start: number, valueFlags: Set<string>): number {
  let i = start;
  while (i < tokens.length) {
    const a = tokens[i];
    if (a === '--') {
      return i + 1;
    }
    if (a.startsWith('-')) {
      i += valueFlags.has(a) ? 2 : 1;
      continue;
    }
    break;
  }
  return i;
}
