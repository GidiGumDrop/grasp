export function load(fn: () => string): string {
  try {
    return fn();
  } catch (e) {
    /* ignore */
  }
  return '';
}
