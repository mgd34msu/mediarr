// What the indexer pages read, and the rules they share: how a setting is shown and sent, and
// how a release is described.

import { keepPreviousData, queryOptions } from "@tanstack/react-query";
import { apiGet } from "./api";
import type {
  AppProfile,
  Category,
  FieldValue,
  HistoryPage,
  IndexerInput,
  IndexerResource,
  IndexerSchema,
  IndexerStatus,
  ReleaseResource,
  SchemaField,
  SearchResults,
  Stats,
} from "./api-types";

export type { AppProfile, Category, FieldValue, HistoryPage, IndexerInput, IndexerResource, IndexerSchema, IndexerStatus, ReleaseResource, SchemaField, SearchResults, Stats };

export const indexersQuery = () => queryOptions({ queryKey: ["indexer", "list"], queryFn: ({ signal }) => apiGet<IndexerResource[]>("/indexer", signal) });

export const indexerSchemaQuery = () =>
  queryOptions({
    queryKey: ["indexer", "schema"],
    queryFn: ({ signal }) => apiGet<IndexerSchema[]>("/indexer/schema", signal),
    // The definitions only change when the server starts again.
    staleTime: Number.POSITIVE_INFINITY,
  });

export const indexerStatusQuery = () => queryOptions({ queryKey: ["indexerStatus"], queryFn: ({ signal }) => apiGet<IndexerStatus[]>("/indexerstatus", signal) });

export const categoriesQuery = () =>
  queryOptions({ queryKey: ["indexer", "categories"], queryFn: ({ signal }) => apiGet<Category[]>("/indexer/categories", signal), staleTime: Number.POSITIVE_INFINITY });

export const appProfilesQuery = () => queryOptions({ queryKey: ["appProfile"], queryFn: ({ signal }) => apiGet<AppProfile[]>("/appprofile", signal) });

export interface StatsView {
  /** Days back from now; 0 for everything. */
  days: number;
}

export const statsQuery = (view: StatsView) =>
  queryOptions({
    queryKey: ["indexerHistory", "stats", view],
    queryFn: ({ signal }) => {
      const start = view.days > 0 ? `?startDate=${encodeURIComponent(new Date(Date.now() - view.days * 86_400_000).toISOString())}` : "";
      return apiGet<Stats>(`/indexerstats${start}`, signal);
    },
    placeholderData: keepPreviousData,
  });

export const HISTORY_PAGE_SIZE = 50;

export interface HistoryView {
  page: number;
  eventType: "" | "query" | "rss" | "grab" | "auth";
}

export const historyQuery = (view: HistoryView) =>
  queryOptions({
    queryKey: ["indexerHistory", "page", view],
    queryFn: ({ signal }) => {
      const params = new URLSearchParams({ page: String(view.page), pageSize: String(HISTORY_PAGE_SIZE) });
      if (view.eventType) params.set("eventType", view.eventType);
      return apiGet<HistoryPage>(`/history?${params.toString()}`, signal);
    },
    placeholderData: keepPreviousData,
  });

export interface SearchView {
  query: string;
  type: "search" | "tvsearch" | "movie" | "music" | "book";
  /** Category ids; empty for all. */
  categories: number[];
  /** Indexer ids; empty for every enabled one. */
  indexers: number[];
}

export const searchQuery = (view: SearchView) =>
  queryOptions({
    queryKey: ["search", view],
    queryFn: ({ signal }) => {
      const params = new URLSearchParams({ type: view.type });
      if (view.query) params.set("query", view.query);
      if (view.categories.length > 0) params.set("categories", view.categories.join(","));
      if (view.indexers.length > 0) params.set("indexerIds", view.indexers.join(","));
      return apiGet<SearchResults>(`/search?${params.toString()}`, signal);
    },
    // A search reaches out to the indexers: it is made again only when asked for.
    staleTime: 5 * 60_000,
    retry: false,
  });

/** The secret the server sends in place of a stored one; sending it back keeps what is stored. */
export const SECRET_MASK = "********";

/** The value a field starts with in a form: what the schema or the indexer has. */
export function initialValue(field: SchemaField): string | boolean {
  if (field.type === "checkbox") return field.value === true || field.value === "true";
  if (field.value === null || field.value === undefined) return "";
  if (typeof field.value === "string") return field.value;
  if (typeof field.value === "number" || typeof field.value === "boolean") return String(field.value);
  return JSON.stringify(field.value);
}

/** The value of a field as the server takes it. */
export function sentValue(field: SchemaField, value: string | boolean): unknown {
  if (field.type === "checkbox") return value === true;
  if (field.type === "number") {
    const text = String(value).trim();
    if (text === "") return null;
    const number = Number(text);
    return Number.isFinite(number) ? number : text;
  }
  return value;
}

/** The fields a person fills in: information blocks are shown, not sent. */
export function editableFields(fields: SchemaField[]): SchemaField[] {
  return fields.filter((field) => field.type !== "info" && field.type !== "displayinfo");
}

export interface IndexerDraft {
  name: string;
  enable: boolean;
  priority: number;
  appProfileId: number | null;
  tags: number[];
  values: Record<string, string | boolean>;
}

/** A form's starting point, from what can be added or from an indexer that was. */
export function draftOf(source: IndexerSchema | IndexerResource): IndexerDraft {
  const values: Record<string, string | boolean> = {};
  for (const field of editableFields(source.fields)) values[field.name] = initialValue(field);
  const added = "id" in source;
  return {
    name: source.name,
    enable: added ? source.enable : true,
    priority: added ? source.priority : 25,
    appProfileId: added ? source.appProfileId : null,
    tags: added ? source.tags : [],
    values,
  };
}

/** What the form sends. */
export function inputOf(source: IndexerSchema | IndexerResource, draft: IndexerDraft): IndexerInput {
  const fields: FieldValue[] = editableFields(source.fields).map((field) => ({ name: field.name, value: sentValue(field, draft.values[field.name] ?? "") }));
  return {
    name: draft.name.trim(),
    implementation: source.implementation,
    definition: source.definition ?? null,
    enable: draft.enable,
    redirect: false,
    priority: draft.priority,
    appProfileId: draft.appProfileId,
    fields,
    tags: draft.tags,
  };
}

/** "1 day", "3 hours": how long ago a release was published. */
export function releaseAge(hours: number): string {
  if (hours < 1) return `${Math.max(0, Math.round(hours * 60))} min`;
  if (hours < 48) return `${Math.round(hours)} h`;
  const days = Math.round(hours / 24);
  return `${days.toLocaleString()} ${days === 1 ? "day" : "days"}`;
}

/** Where the categories of a release are shown: the most specific name of each. */
export function categoryNames(release: ReleaseResource): string {
  const names = release.categories.filter((c) => c.id < 100_000).map((c) => c.name);
  return names.length > 0 ? [...new Set(names)].join(", ") : "Other";
}

/** Narrows the schema list to what a search finds in names, descriptions and languages. */
export function filterSchema(list: IndexerSchema[], text: string, protocol: "" | "torrent" | "usenet", privacy: "" | "public" | "semiPrivate" | "private"): IndexerSchema[] {
  const needle = text.trim().toLowerCase();
  return list.filter(
    (schema) =>
      (protocol === "" || schema.protocol === protocol) &&
      (privacy === "" || schema.privacy === privacy) &&
      (needle === "" || schema.name.toLowerCase().includes(needle) || schema.description.toLowerCase().includes(needle) || schema.language.toLowerCase() === needle),
  );
}

export const PRIVACY_LABEL: Record<string, string> = { public: "Public", semiPrivate: "Semi-private", private: "Private" };
export const PROTOCOL_LABEL: Record<string, string> = { torrent: "Torrent", usenet: "Usenet" };
