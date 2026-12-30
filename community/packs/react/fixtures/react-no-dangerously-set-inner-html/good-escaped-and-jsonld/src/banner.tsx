export function Banner({ text }: { text: string }) {
  return <div>{text}</div>;
}

export function StructuredData({ payload }: { payload: string }) {
  return <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: payload }} />;
}
