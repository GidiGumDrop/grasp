export function DocsLink(props: any) {
  return (
    <div>
      <a href="https://example.com" target="_blank" rel="noopener noreferrer">
        Docs
      </a>
      <a {...props} target="_blank">
        Spread
      </a>
    </div>
  );
}
