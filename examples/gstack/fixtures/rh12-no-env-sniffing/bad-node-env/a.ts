export function run(): boolean {
  return process.env.NODE_ENV === 'test';
}
