import { useState } from "react";
import { cn } from "@/ui/cn";
import { Icon } from "@/ui/Icon";

/** A poster, cover or picture of a person, or a sign of what it would show where there is none or it cannot be had. */
export function Artwork({ src, alt, icon, className }: { src: string | undefined; alt: string; icon: string; className?: string }) {
  // It may still come: a picture that failed is asked for again (`askAgainForPictures`).
  const [failed, setFailed] = useState<string>();
  const missing = !src || failed === src;
  return (
    <div className={cn("relative overflow-hidden rounded-lg bg-line/40", className)}>
      {src ? (
        <img
          src={src}
          alt={alt}
          loading="lazy"
          decoding="async"
          onError={() => setFailed(src)}
          onLoad={() => setFailed(undefined)}
          // The browser draws its sign for a broken picture in one that failed.
          className={cn("absolute inset-0 size-full object-cover", missing && "invisible")}
        />
      ) : null}
      {missing ? (
        <div className="absolute inset-0 flex items-center justify-center text-ink-muted">
          <Icon name={icon} className="size-10 max-w-2/3" />
        </div>
      ) : null}
    </div>
  );
}
