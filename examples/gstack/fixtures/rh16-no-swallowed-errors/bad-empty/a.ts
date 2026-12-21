export function load(fn: () => string): string {
  try {
    return fn();
  } catch {}
  return '';
}
