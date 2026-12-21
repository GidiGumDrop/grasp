export function run(s: string) {
  return new Function(s)();
}
