function checkOk(v: boolean) {
  expect(v).toBe(true);
}
test('delegates assertion', () => {
  checkOk(true);
});
