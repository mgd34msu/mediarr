import { type ReactNode, useState } from "react";
import { localSrc } from "@/lib/requests";
import { cn } from "@/ui/cn";

/**
 * A user's picture. Where there is none, or it cannot be shown (it is gone, or lives at an
 * address this page may not load from), `children` stand in for it.
 */
export function UserPicture({ src, className, children }: { src: string | null | undefined; className?: string; children: ReactNode }) {
  const address = localSrc(src);
  // Which address failed, so that a new picture is tried again.
  const [failed, setFailed] = useState<string>();
  if (!address || address === failed) return children;
  return <img src={address} alt="" className={cn("shrink-0 rounded-full object-cover", className)} onError={() => setFailed(address)} />;
}
