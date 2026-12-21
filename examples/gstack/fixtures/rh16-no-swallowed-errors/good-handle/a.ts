export function load(fn: () => string): string {
  try {
    return fn();
  } catch (e) {
    console.error(e);
    return '';
  }
}
