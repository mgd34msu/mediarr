// What the interface knows of a media type besides what its descriptor says: the few things a
// module brings to the screens of its own, as the backend's modules bring their own routes.
// The screens are the same for every media type; they ask here, by the descriptor's id, and a
// type that is not listed gets the defaults.

import type { LinkProps } from "@tanstack/react-router";
import { t } from "@/lib/i18n";
import type { MediaTypeDescriptor } from "@/lib/shapes";

export interface AreaLink {
  to: NonNullable<LinkProps["to"]>;
  label: () => string;
  icon: string;
}

export interface MediaModuleUi {
  /** The shape of the type's pictures: film posters stand, album covers are square. */
  artwork: "poster" | "square";
  /** Pages of the area that only this type has, linked from its library. */
  pages: AreaLink[];
  /**
   * A title is taken out of the library by the type's own route, which can delete its files
   * and keep it from being added again by a list; otherwise by the shared one.
   */
  ownRemoval: boolean;
}

const DEFAULTS: MediaModuleUi = { artwork: "poster", pages: [], ownRemoval: false };

const MODULES: Record<string, Partial<MediaModuleUi>> = {
  movie: {
    pages: [{ to: "/$area/collections", label: () => t("Collections"), icon: "library" }],
    ownRemoval: true,
  },
  series: { ownRemoval: true },
  artist: { artwork: "square", ownRemoval: true },
};

export function moduleOf(type: Pick<MediaTypeDescriptor, "id">): MediaModuleUi {
  return { ...DEFAULTS, ...MODULES[type.id] };
}

/** Whether a page that only some types have belongs to this type. */
export function hasPage(type: Pick<MediaTypeDescriptor, "id">, to: AreaLink["to"]): boolean {
  return moduleOf(type).pages.some((page) => page.to === to);
}
