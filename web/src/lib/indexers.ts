import { formatAmount } from "@/lib/format";
// What the indexer pages read, and the rules they share: how a setting is shown and sent, and
// how a release is described.

import { keepPreviousData, queryOptions } from "@tanstack/react-query";
import { apiGet, apiPost } from "./api";
import type {
  AppProfile,
  AppProfileInput,
  BulkChange,
  Category,
  FieldValue,
  HistoryPage,
  IndexerInput,
  IndexerResource,
  IndexerSchema,
  IndexerFlag,
  IndexerStatus,
  ProxyInput,
  ProxyResource,
  ReleaseResource,
  SchemaField,
  SearchQuery,
  SearchRequest,
  SearchResults,
  SearchType,
  Stats,
  TagChange,
  TestOutcome,
} from "./api-types";
import { locale, t } from "@/lib/i18n";

export type {
  AppProfile,
  AppProfileInput,
  BulkChange,
  Category,
  FieldValue,
  HistoryPage,
  IndexerFlag,
  IndexerInput,
  IndexerResource,
  IndexerSchema,
  IndexerStatus,
  ProxyInput,
  ProxyResource,
  ReleaseResource,
  SchemaField,
  SearchResults,
  SearchType,
  Stats,
  TagChange,
  TestOutcome,
};

export const indexersQuery = () =>
  queryOptions({
    queryKey: ["indexer", "list"],
    queryFn: ({ signal }) => apiGet<IndexerResource[]>("/indexer", signal),
  });

export const indexerSchemaQuery = () =>
  queryOptions({
    queryKey: ["indexer", "schema"],
    queryFn: ({ signal }) => apiGet<IndexerSchema[]>("/indexer/schema", signal),
    // The definitions only change when the server starts again.
    staleTime: Number.POSITIVE_INFINITY,
  });

export const indexerStatusQuery = () =>
  queryOptions({
    queryKey: ["indexerStatus"],
    queryFn: ({ signal }) => apiGet<IndexerStatus[]>("/indexerstatus", signal),
  });

export const categoriesQuery = () =>
  queryOptions({
    queryKey: ["indexer", "categories"],
    queryFn: ({ signal }) => apiGet<Category[]>("/indexer/categories", signal),
    staleTime: Number.POSITIVE_INFINITY,
  });

export const appProfilesQuery = () =>
  queryOptions({
    queryKey: ["appProfile", "list"],
    queryFn: ({ signal }) => apiGet<AppProfile[]>("/appprofile", signal),
  });

/** What a new app profile starts as. */
export const appProfileSchemaQuery = () =>
  queryOptions({
    queryKey: ["appProfile", "schema"],
    queryFn: ({ signal }) =>
      apiGet<AppProfileInput>("/appprofile/schema", signal),
    staleTime: Number.POSITIVE_INFINITY,
  });

export const proxiesQuery = () =>
  queryOptions({
    queryKey: ["indexerProxy", "list"],
    queryFn: ({ signal }) => apiGet<ProxyResource[]>("/indexerproxy", signal),
  });

/** The kinds of proxy that can be added, each with its settings. */
export const proxySchemaQuery = () =>
  queryOptions({
    queryKey: ["indexerProxy", "schema"],
    queryFn: ({ signal }) =>
      apiGet<ProxyResource[]>("/indexerproxy/schema", signal),
    staleTime: Number.POSITIVE_INFINITY,
  });

export interface StatsView {
  /** Days back from now; 0 for everything. */
  days: number;
}

export const statsQuery = (view: StatsView) =>
  queryOptions({
    queryKey: ["indexerHistory", "stats", view],
    queryFn: ({ signal }) => {
      const start =
        view.days > 0
          ? `?startDate=${encodeURIComponent(new Date(Date.now() - view.days * 86_400_000).toISOString())}`
          : "";
      return apiGet<Stats>(`/indexerstats${start}`, signal);
    },
    placeholderData: keepPreviousData,
  });

export const HISTORY_PAGE_SIZE = 50;

export interface HistoryView {
  page: number;
  eventType: "" | "query" | "rss" | "grab" | "auth" | "info";
}

/** The identifiers and details a search can narrow to, as typed: empty where not given. */
export interface SearchDetails {
  imdbId: string;
  tmdbId: string;
  tvdbId: string;
  year: string;
  season: string;
  episode: string;
  artist: string;
  album: string;
  author: string;
  title: string;
}

export const NO_DETAILS: SearchDetails = {
  imdbId: "",
  tmdbId: "",
  tvdbId: "",
  year: "",
  season: "",
  episode: "",
  artist: "",
  album: "",
  author: "",
  title: "",
};

/** Which details each kind of search takes, in Newznab's terms. */
export const DETAILS_OF: Record<SearchType, (keyof SearchDetails)[]> = {
  search: [],
  movie: ["imdbId", "tmdbId", "year"],
  tvsearch: ["tvdbId", "imdbId", "tmdbId", "season", "episode"],
  music: ["artist", "album", "year"],
  book: ["author", "title"],
};

/** Details sent as whole numbers. */
export const NUMERIC_DETAILS: ReadonlySet<keyof SearchDetails> = new Set([
  "tmdbId",
  "tvdbId",
  "year",
  "season",
]);

export interface SearchView {
  query: string;
  type: SearchType;
  /** Only the details the kind of search takes, already checked. */
  details: SearchDetails;
  /** Category ids; empty for all. */
  categories: number[];
  /** Indexer ids; empty for every enabled one. */
  indexers: number[];
  /** Only Usenet or only torrent indexers; null for both. */
  protocol: "usenet" | "torrent" | null;
}

/** Why a detail cannot be sent as typed; nothing when it can. */
export function detailProblem(
  key: keyof SearchDetails,
  value: string,
): string | undefined {
  const text = value.trim();
  if (text === "") return undefined;
  if (NUMERIC_DETAILS.has(key))
    return /^\d+$/.test(text) ? undefined : t("A whole number.");
  if (key === "imdbId")
    return /^(tt)?\d+$/i.test(text)
      ? undefined
      : t("An IMDb id, such as tt0111161.");
  return undefined;
}

/** The search as the server takes it. */
export function searchRequestOf(view: SearchView): SearchRequest {
  const query: SearchQuery = {
    kind: view.type,
    categories: view.categories,
    interactive: true,
  };
  if (view.query) query.term = view.query;
  for (const key of DETAILS_OF[view.type]) {
    const text = view.details[key].trim();
    if (text === "") continue;
    switch (key) {
      case "tmdbId":
      case "tvdbId":
      case "year":
      case "season":
        query[key] = Number(text);
        break;
      case "imdbId":
        query.imdbId = /^tt/i.test(text) ? text.toLowerCase() : `tt${text}`;
        break;
      default:
        query[key] = text;
    }
  }
  if (view.protocol) query.protocol = view.protocol;
  return { query, indexerIds: view.indexers, mode: "interactive" };
}

// Which asking a view belongs to. Each asking makes a view of its own, so that the same words
// asked for again are a new search and not the answer kept from before.
const askings = new WeakMap<SearchView, number>();
let lastAsking = 0;

function askingOf(view: SearchView): number {
  let asking = askings.get(view);
  if (asking === undefined) {
    asking = ++lastAsking;
    askings.set(view, asking);
  }
  return asking;
}

export const searchQuery = (view: SearchView) =>
  queryOptions({
    queryKey: ["search", view, askingOf(view)],
    queryFn: ({ signal }) =>
      apiPost<SearchResults>("/search", searchRequestOf(view), signal),
    // A search reaches out to the indexers, whose daily requests are counted: it is made when
    // asked for and at no other time, not when the page is come back to or the connection is.
    staleTime: Number.POSITIVE_INFINITY,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
    meta: { onlyOnRequest: true },
    retry: false,
  });

/** The secret the server sends in place of a stored one; sending it back keeps what is stored. */
export const SECRET_MASK = "********";

/** What a form holds for one field: text, on or off, or the options chosen in a multiselect. */
export type FieldDraftValue = string | boolean | string[];

/** The value a field starts with in a form: what the schema or the indexer has. */
export function initialValue(field: SchemaField): FieldDraftValue {
  if (field.type === "checkbox")
    return field.value === true || field.value === "true";
  if (field.type === "multiselect")
    return Array.isArray(field.value)
      ? field.value.map((item) => String(item))
      : [];
  if (field.value === null || field.value === undefined) return "";
  if (typeof field.value === "string") return field.value;
  if (typeof field.value === "number" || typeof field.value === "boolean")
    return String(field.value);
  return JSON.stringify(field.value);
}

/** The value of a field as the server takes it. */
export function sentValue(field: SchemaField, value: FieldDraftValue): unknown {
  if (field.type === "checkbox") return value === true;
  if (field.type === "multiselect") return Array.isArray(value) ? value : [];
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
  return fields.filter(
    (field) => field.type !== "info" && field.type !== "displayinfo",
  );
}

/** What a form holds for each field it shows, as it starts. */
export function fieldDrafts(
  fields: SchemaField[],
): Record<string, FieldDraftValue> {
  const values: Record<string, FieldDraftValue> = {};
  for (const field of editableFields(fields))
    values[field.name] = initialValue(field);
  return values;
}

/** The fields as the server takes them. */
export function fieldValues(
  fields: SchemaField[],
  values: Record<string, FieldDraftValue>,
): FieldValue[] {
  return editableFields(fields).map((field) => ({
    name: field.name,
    value: sentValue(
      field,
      values[field.name] ?? (field.type === "multiselect" ? [] : ""),
    ),
  }));
}

/** The field a Cardigann definition reads the answer to its login captcha from. */
export const CAPTCHA_FIELD = "cardigannCaptcha";

/** What `checkCaptcha` answers: the captcha the site shows, or nothing when it shows none. */
export interface CaptchaAnswer {
  captchaRequest: {
    type: string;
    contentType: string;
    imageData: string;
  } | null;
}

export interface IndexerDraft {
  name: string;
  enable: boolean;
  priority: number;
  appProfileId: number | null;
  tags: number[];
  values: Record<string, FieldDraftValue>;
}

/** A form's starting point, from what can be added or from an indexer that was. */
export function draftOf(source: IndexerSchema | IndexerResource): IndexerDraft {
  const values = fieldDrafts(source.fields);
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
export function inputOf(
  source: IndexerSchema | IndexerResource,
  draft: IndexerDraft,
): IndexerInput {
  const fields = fieldValues(source.fields, draft.values);
  return {
    name: draft.name.trim(),
    implementation: source.implementation,
    definition: source.definition ?? null,
    enable: draft.enable,
    // The form does not offer it: what an indexer has stays.
    redirect: "id" in source && source.redirect,
    priority: draft.priority,
    appProfileId: draft.appProfileId,
    fields,
    tags: draft.tags,
  };
}

export interface ProxyDraft {
  name: string;
  tags: number[];
  values: Record<string, FieldDraftValue>;
}

/** A proxy form's starting point, from a kind of proxy or from a proxy that was added. */
export function proxyDraftOf(
  source: ProxyResource,
  added: boolean,
): ProxyDraft {
  return {
    name: added ? source.name : "",
    tags: added ? source.tags : [],
    values: fieldDrafts(source.fields),
  };
}

export function proxyInputOf(
  source: ProxyResource,
  draft: ProxyDraft,
): ProxyInput {
  return {
    name: draft.name.trim(),
    implementation: source.implementation,
    fields: fieldValues(source.fields, draft.values),
    tags: draft.tags,
  };
}

/** "1 day", "3 hours": how long ago a release was published. */
export function releaseAge(hours: number): string {
  const short = (value: number, unit: "minute" | "hour") =>
    new Intl.NumberFormat(locale(), {
      style: "unit",
      unit,
      unitDisplay: "short",
    }).format(value);
  if (hours < 1) return short(Math.max(0, Math.round(hours * 60)), "minute");
  if (hours < 48) return short(Math.round(hours), "hour");
  return formatAmount(Math.round(hours / 24), "day");
}

/** Where the categories of a release are shown: the most specific name of each. */
export function categoryNames(release: ReleaseResource): string {
  const names = release.categories
    .filter((c) => c.id < 100_000)
    .map((c) => c.name);
  return names.length > 0 ? [...new Set(names)].join(", ") : t("Other");
}

/** Narrows the schema list to what a search finds in names, descriptions and languages. */
export function filterSchema(
  list: IndexerSchema[],
  text: string,
  protocol: "" | "torrent" | "usenet",
  privacy: "" | "public" | "semiPrivate" | "private",
): IndexerSchema[] {
  const needle = text.trim().toLowerCase();
  return list.filter(
    (schema) =>
      (protocol === "" || schema.protocol === protocol) &&
      (privacy === "" || schema.privacy === privacy) &&
      (needle === "" ||
        schema.name.toLowerCase().includes(needle) ||
        schema.description.toLowerCase().includes(needle) ||
        schema.language.toLowerCase() === needle),
  );
}

export const PRIVACY_LABEL: Record<string, string> = {
  public: t("Public"),
  semiPrivate: t("Semi-private"),
  private: t("Private"),
};
export const FLAG_LABEL: Record<IndexerFlag, string> = {
  internal: t("Internal"),
  exclusive: t("Exclusive"),
  freeleech: t("Freeleech"),
  neutralleech: t("Neutral leech"),
  halfleech: t("Half leech"),
  scene: t("Scene"),
  doubleupload: t("Double upload"),
};

export const PROTOCOL_LABEL: Record<string, string> = {
  torrent: t("Torrent"),
  usenet: t("Usenet"),
};
