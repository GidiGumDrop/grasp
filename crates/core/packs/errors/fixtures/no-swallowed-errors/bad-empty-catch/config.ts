export function load(text: string) {
  try {
    return JSON.parse(text);
  } catch {}
}
