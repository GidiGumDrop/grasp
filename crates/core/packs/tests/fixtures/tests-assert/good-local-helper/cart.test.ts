import { app } from "./app";

describe("compression", () => {
  const compresses = async (path: string) => {
    const response = await app.request(path);
    expect(response.headers.get("Content-Encoding")).toBe("gzip");
  };

  it("handles large pages", async () => {
    await compresses("/large");
  });
});
