import { ArrowLeft } from "lucide-react";
import { Link } from "react-router-dom";

const className = "btn-secondary !h-9 !px-3 !text-[13px] shrink-0";

/** Przycisk „Wróć” w nagłówku podstron: link (`to`) albo akcja w obrębie strony (`onClick`). */
export function BackLink(props: { to: string } | { onClick: () => void }) {
  const content = (
    <>
      <ArrowLeft aria-hidden="true" className="size-4 text-ink-muted" />
      <span>Wróć</span>
    </>
  );
  return "to" in props ? (
    <Link to={props.to} className={className}>
      {content}
    </Link>
  ) : (
    <button type="button" onClick={props.onClick} className={className}>
      {content}
    </button>
  );
}
