export function run(): boolean {
  return Boolean(process.env.CI);
}
