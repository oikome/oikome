// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

import { isValidElement, useState } from "react";
import type { ReactNode } from "react";
import ReactMarkdown from "react-markdown";
import rehypeRaw from "rehype-raw";
import rehypeSanitize, { defaultSchema } from "rehype-sanitize";
import remarkGfm from "remark-gfm";
import { plainClick } from "./router";

const sanitizeSchema = {
  ...defaultSchema,
  tagNames: [...(defaultSchema.tagNames ?? []), "details", "summary"],
  attributes: {
    ...defaultSchema.attributes,
    details: ["open"],
    summary: [],
  },
};

function nodeText(node: ReactNode): string {
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(nodeText).join("");
  if (isValidElement<{ children?: ReactNode }>(node)) return nodeText(node.props.children);
  return "";
}

function headingId(children: ReactNode, used: Map<string, number>): string {
  const base = nodeText(children)
    .toLowerCase()
    .trim()
    .replace(/[^\p{Letter}\p{Number}\p{Mark}\s_-]/gu, "")
    .replace(/\s+/g, "-");
  const count = used.get(base) ?? 0;
  used.set(base, count + 1);
  return count === 0 ? base : `${base}-${count}`;
}

export function linkedFilePath(href: string, currentPath: string): string | undefined {
  if (href.startsWith("/") || /[\\\u0000-\u001f\u007f]/.test(href)) return undefined;
  const raw = href.split("#", 1)[0]?.split("?", 1)[0] ?? "";
  const parts = currentPath.split("/").slice(0, -1);
  for (const encoded of raw.split("/")) {
    let part: string;
    try {
      part = decodeURIComponent(encoded);
    } catch {
      return undefined;
    }
    if (!part || part === ".") continue;
    if (part === "..") {
      if (parts.length === 0) return undefined;
      parts.pop();
    } else {
      if (part.includes("/") || part.includes("\\") || /[\u0000-\u001f\u007f]/.test(part)) return undefined;
      parts.push(part);
    }
  }
  return parts.length > 0 ? parts.join("/") : undefined;
}

/** What a picture says when it isn't shown: its text, else its file name. */
function ImageAlt({ alt, src }: { alt?: string; src?: string }) {
  const name = src?.split(/[?#]/, 1)[0]?.split("/").pop() ?? "";
  let shown = name;
  try {
    shown = decodeURIComponent(name);
  } catch {
    // A name that is not valid percent-encoding is shown as written.
  }
  return <span className="screen-markdown__image-alt">{alt || shown}</span>;
}

/** A picture of the collection, or its text when it can't be read. */
function CollectionImage({ src, alt, title, href }: { src: string; alt?: string; title?: string; href: string }) {
  const [failed, setFailed] = useState(false);
  if (failed) return <ImageAlt alt={alt} src={href} />;
  return (
    <img
      className="screen-markdown__image"
      src={src}
      alt={alt ?? ""}
      title={title}
      loading="lazy"
      decoding="async"
      onError={() => setFailed(true)}
    />
  );
}

export default function MarkdownView({
  text,
  currentPath,
  imageSrc,
  onOpen,
  onAnchor,
  onUnavailable,
}: {
  text: string;
  currentPath: string;
  /** Where a file of the collection is read from, for its pictures. */
  imageSrc: (path: string) => string;
  onOpen: (path: string) => void;
  onAnchor: () => void;
  onUnavailable: (href: string, outside: boolean) => void;
}) {
  const usedHeadings = new Map<string, number>();
  return (
    <article className="screen-markdown">
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        rehypePlugins={[rehypeRaw, [rehypeSanitize, sanitizeSchema]]}
        components={{
          h1: ({ children, ...props }) => <h1 id={props.id ?? headingId(children, usedHeadings)} {...props}>{children}</h1>,
          h2: ({ children, ...props }) => <h2 id={props.id ?? headingId(children, usedHeadings)} {...props}>{children}</h2>,
          h3: ({ children, ...props }) => <h3 id={props.id ?? headingId(children, usedHeadings)} {...props}>{children}</h3>,
          h4: ({ children, ...props }) => <h4 id={props.id ?? headingId(children, usedHeadings)} {...props}>{children}</h4>,
          h5: ({ children, ...props }) => <h5 id={props.id ?? headingId(children, usedHeadings)} {...props}>{children}</h5>,
          h6: ({ children, ...props }) => <h6 id={props.id ?? headingId(children, usedHeadings)} {...props}>{children}</h6>,
          a: ({ children, href, ...props }) => {
            if (!href) return <span>{children}</span>;
            const external = /^(https?:)?\/\//i.test(href);
            const scheme = /^[a-z][a-z\d+.-]*:/i.test(href);
            return (
              <a
                {...props}
                href={href}
                target={external ? "_blank" : undefined}
                rel={external ? "noreferrer nofollow" : undefined}
                onClick={(event) => {
                  if (external || (scheme && !href.startsWith("#"))) return;
                  event.preventDefault();
                  if (!plainClick(event)) return;
                  if (href.startsWith("#")) {
                    try {
                      const id = decodeURIComponent(href.slice(1));
                      const viewer = event.currentTarget.closest(".screen-fileview");
                      const target = [`user-content-${id}`, id]
                        .map((candidate) => document.getElementById(candidate))
                        .find((candidate) => candidate && viewer?.contains(candidate));
                      if (target) {
                        target.scrollIntoView({ block: "start" });
                        onAnchor();
                      } else {
                        onUnavailable(href, false);
                      }
                    } catch {
                      onUnavailable(href, false);
                    }
                    return;
                  }
                  const path = linkedFilePath(href, currentPath);
                  if (path) onOpen(path);
                  else onUnavailable(href, true);
                }}
              >
                {children}
              </a>
            );
          },
          // A picture in the same collection is shown, by the same rule as a
          // link; one outside it or on the web is not loaded, only named.
          img: ({ src, alt, title }) => {
            const href = typeof src === "string" ? src : undefined;
            const path =
              href && !/^([a-z][a-z\d+.-]*:|\/\/)/i.test(href) ? linkedFilePath(href, currentPath) : undefined;
            return path ? (
              <CollectionImage key={path} src={imageSrc(path)} alt={alt} title={title} href={href ?? path} />
            ) : (
              <ImageAlt alt={alt} src={href} />
            );
          },
          input: ({ checked, type, ...props }) =>
            type === "checkbox" ? <input {...props} type="checkbox" checked={checked} disabled readOnly /> : null,
        }}
      >
        {text}
      </ReactMarkdown>
    </article>
  );
}
