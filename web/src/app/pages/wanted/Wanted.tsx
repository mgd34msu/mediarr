import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useSearch } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPost } from "@/lib/api";
import type { Command, MediaTypeDescriptor, WantedEntry } from "@/lib/api-types";
import { formatBytes } from "@/lib/format";
import { dataImages, pickDataImage, pictureSrc, WANTED_PAGE_SIZE, wantedQuery } from "@/lib/library";
import { mediaTypesQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField, Switch } from "@/ui/form";
import { Pagination } from "@/ui/Pagination";
import { Artwork } from "../MetadataSearch";
import { t } from "@/lib/i18n";

type Kind = "missing" | "cutoff";

function itemLabel(entry: WantedEntry, type: MediaTypeDescriptor | undefined): string {
  const item = entry.item;
  if (!item) return "";
  const kind = type?.itemKinds.find((candidate) => candidate.id === item.kind);
  const label = kind?.numbered && item.number !== null ? `${kind.label} ${item.number}` : (kind?.label ?? item.kind);
  return item.name && item.name !== label ? `${label} · ${item.name}` : label;
}

function columns(kind: Kind, type: MediaTypeDescriptor | undefined): Column<WantedEntry>[] {
  return [
    {
      id: "title",
      header: type?.titleLabel ?? t("Title"),
      primary: true,
      cell: (entry) => {
        const poster = pickDataImage(dataImages(entry.title), "poster", "cover");
        return (
          <span className="flex items-center gap-3">
            <Artwork src={poster ? pictureSrc(poster.url, 180) : undefined} alt="" icon={type?.icon ?? "library"} className="hidden aspect-[2/3] w-10 shrink-0 sm:block" />
            <span className="min-w-0">
              {type ? (
                <Link to="/$area/$titleId" params={{ area: type.area, titleId: String(entry.title.id) }} className="text-accent underline-offset-4 hover:underline">
                  {entry.title.name}
                  {entry.title.year ? ` (${entry.title.year})` : ""}
                </Link>
              ) : (
                entry.title.name
              )}
              {entry.item ? <span className="block text-sm text-ink-muted">{itemLabel(entry, type)}</span> : null}
            </span>
          </span>
        );
      },
    },
    { id: "version", header: t("Version"), wideOnly: true, cell: (entry) => entry.versionName },
    { id: "release", header: t("Release date"), cell: (entry) => (entry.releaseDate ? entry.releaseDate.slice(0, 10) : "") },
    {
      id: "state",
      header: kind === "cutoff" ? t("Has") : t("Available"),
      cell: (entry) =>
        kind === "cutoff" ? (
          <span className="flex flex-wrap gap-1">
            {entry.files.map((file) => (
              <Badge key={file.id} tone="warn">
                {file.qualityName} · {formatBytes(file.size)}
              </Badge>
            ))}
          </span>
        ) : entry.available ? (
          <Badge tone="ok">{t("Available")}</Badge>
        ) : (
          <Badge>{t("Not yet")}</Badge>
        ),
    },
  ];
}

/** What a media type still wants: titles or items with no file, or with files below the cutoff. */
function WantedPage({ kind }: { kind: Kind }) {
  const from = kind === "missing" ? "/wanted/missing" : "/wanted/cutoff";
  const view = useSearch({ from });
  const navigate = useNavigate({ from });
  const types = useQuery(mediaTypesQuery());
  const mediaType = view.mediaType || types.data?.[0]?.id || "";
  const type = types.data?.find((candidate) => candidate.id === mediaType);
  const [monitored, setMonitored] = useState(true);
  const list = useQuery({ ...wantedQuery(kind, { mediaType, page: view.page, monitored, sortKey: "releaseDate", ascending: false }), enabled: mediaType !== "" });
  const searchAll = useAction(() => apiPost<Command>("/command", { name: "WantedSearch", body: { mediaType, cutoff: kind === "cutoff" } }), {
    refresh: ["command"],
    done: () => (kind === "cutoff" ? t("Searching for everything below its cutoff") : t("Searching for everything missing")),
    failed: t("The search was not started."),
  });
  const searchOne = useAction((entry: WantedEntry) => apiPost("/release/search/automatic", { titleId: entry.title.id, versionId: entry.versionId, itemIds: entry.item ? [entry.item.id] : [] }), {
    refresh: ["queue", "history"],
    done: (_, entry) => t("Searched for {name}", { name: entry.title.name }),
    failed: t("The search did not run."),
  });

  return (
    <>
      <div className="mb-4 flex flex-wrap items-end gap-4">
        {(types.data?.length ?? 0) > 1 ? (
          <div className="w-full sm:w-56">
            <SelectField label={t("Media type")} value={mediaType} onChange={(event) => void navigate({ search: { mediaType: event.target.value, page: 1 } })}>
              {types.data?.map((candidate) => (
                <option key={candidate.id} value={candidate.id}>
                  {candidate.plural}
                </option>
              ))}
            </SelectField>
          </div>
        ) : null}
        <div className="sm:w-64">
          <Switch label={t("Monitored only")} checked={monitored} onChange={setMonitored} />
        </div>
        <div className="ms-auto">
          <Button variant="primary" icon="search" busy={searchAll.isPending} disabled={mediaType === ""} onClick={() => searchAll.mutate(undefined)}>
            {t("Search all")}
          </Button>
        </div>
      </div>
      <QueryView query={list} loading={t("Loading what is wanted")} failure={t("What is wanted could not be loaded.")}>
        {(page) =>
          page.records.length === 0 ? (
            <EmptyState icon="check" title={kind === "missing" ? t("Nothing is missing") : t("Everything has reached its cutoff")}>
              {kind === "missing" ? t("Every monitored title that is out has a file.") : t("No file is below the cutoff of its quality profile.")}
            </EmptyState>
          ) : (
            <>
              <DataList
                label={kind === "missing" ? t("Missing") : t("Cutoff unmet")}
                columns={columns(kind, type)}
                rows={page.records}
                rowKey={(entry) => `${entry.versionId}-${entry.item?.id ?? 0}`}
                actions={(entry) => (
                  <Button variant="quiet" icon="search" busy={searchOne.isPending && searchOne.variables === entry} onClick={() => searchOne.mutate(entry)}>
                    {t("Search")}
                  </Button>
                )}
              />
              <Pagination page={page.page} pageSize={WANTED_PAGE_SIZE} total={page.total} onPage={(next) => void navigate({ search: { mediaType: view.mediaType, page: next } })} />
            </>
          )
        }
      </QueryView>
    </>
  );
}

export const WantedMissingPage = () => <WantedPage kind="missing" />;
export const WantedCutoffPage = () => <WantedPage kind="cutoff" />;
