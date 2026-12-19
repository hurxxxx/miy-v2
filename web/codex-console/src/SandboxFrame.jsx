import React, { useRef } from "react";

// Send a single document to the trusted same-site bootstrap. Both the iframe
// sandbox and the bootstrap's response policy give it an opaque origin.
export default function SandboxFrame({ title, html, port }) {
  const sent = useRef(false);
  return (
    <iframe
      title={title}
      sandbox="allow-scripts"
      referrerPolicy="no-referrer"
      src="/artifact-preview.html"
      onLoad={(e) => {
        if (sent.current) return;
        sent.current = true;
        port.current?.close();
        const channel = new MessageChannel();
        port.current = channel.port1;
        e.currentTarget.contentWindow.postMessage({ html }, "*", [channel.port2]);
      }}
    />
  );
}
