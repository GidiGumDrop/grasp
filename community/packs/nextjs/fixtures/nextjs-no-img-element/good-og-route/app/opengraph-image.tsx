import { ImageResponse } from "next/og";

export function GET() {
  return new ImageResponse(<img src="https://example.com/a.png" width={120} height={120} />);
}
