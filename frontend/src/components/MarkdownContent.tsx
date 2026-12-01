import ReactMarkdown from "react-markdown";
import rehypeKatex from "rehype-katex";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";

const CODE_SEGMENT_RE = /(```[\s\S]*?```|~~~[\s\S]*?~~~|`[^`\n]+`)/g;

/**
 * Konwertuje standardowe ograniczniki LaTeX `\(...\)` oraz `\[...\]`
 * na składnię `$...$` i `$$...$$` obsługiwaną przez `remark-math`,
 * pozostawiając bloki i fragmenty kodu nienaruszone.
 */
export function normalizeMathDelimiters(source: string): string {
  const parts = source.split(CODE_SEGMENT_RE);
  return parts
    .map((part, idx) => {
      if (idx % 2 === 1) return part;
      return part
        .replace(/\\\[([\s\S]*?)\\\]/g, (_match, expr: string) => {
          const trimmed = expr.trim();
          return trimmed ? `\n$$\n${trimmed}\n$$\n` : "";
        })
        .replace(/\\\(([\s\S]*?)\\\)/g, (_match, expr: string) => {
          const trimmed = expr.trim();
          return trimmed ? `$${trimmed}$` : "";
        });
    })
    .join("");
}

interface MarkdownContentProps {
  source: string;
  className?: string;
}

export function MarkdownContent({ source, className = "" }: MarkdownContentProps) {
  const normalized = normalizeMathDelimiters(source);

  return (
    <div className={`pw-markdown ${className}`.trim()}>
      <ReactMarkdown
        remarkPlugins={[remarkGfm, remarkMath]}
        rehypePlugins={[[rehypeKatex, { throwOnError: false, strict: false }]]}
        components={{
          a: ({ href, children, ...rest }) => (
            <a
              href={href}
              target={href?.startsWith("#") ? undefined : "_blank"}
              rel={href?.startsWith("#") ? undefined : "noopener noreferrer"}
              {...rest}
            >
              {children}
            </a>
          ),
          table: ({ children, ...rest }) => (
            <div className="pw-table-wrap">
              <table {...rest}>{children}</table>
            </div>
          ),
        }}
      >
        {normalized}
      </ReactMarkdown>
    </div>
  );
}
