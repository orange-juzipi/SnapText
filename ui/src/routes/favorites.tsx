import { useQuery } from "@tanstack/react-query";
import { Star } from "lucide-react";
import { ListSearch, PagedList, SourceFilter, usePageFilters } from "@/components/paged-list";
import { RecordRow } from "@/components/record-row";
import { Button } from "@/components/ui/button";
import { Select } from "@/components/ui/select";
import { searchFavorites } from "@/lib/api";
import { labelsForLanguage } from "@/lib/labels";
import { PAGE_SIZE, useConfigQuery } from "@/lib/queries";

/** 收藏快照独立于历史展示，星标可直接移除当前版本。 */
export function FavoritesPage() {
  const labels = labelsForLanguage(useConfigQuery().data?.ui.language);
  const defaults = { source: "", kind: "" };
  const { filters, filter, keyword, waiting, setPage } = usePageFilters("favorites", defaults);
  const { page, source, kind, query } = filters;
  const filtered = Boolean(keyword || source || kind);
  const favorites = useQuery({
    queryKey: ["favorites", "page", keyword, source, kind, page, PAGE_SIZE],
    queryFn: () => searchFavorites(page, keyword, source, kind),
    enabled: !waiting,
  });

  return (
    <section className="history-card" aria-label={labels.favorites}>
      <div className="history-filter-stack">
        <h1 className="sr-only">{labels.favorites}</h1>
        <div className="history-toolbar" role="search">
          <ListSearch label={labels.searchFavorites} value={query} onChange={(value) => filter({ query: value })} />
          <SourceFilter labels={labels} value={source} onChange={(value) => filter({ source: value })} />
          <Select aria-label={labels.favoriteKind} value={kind} onChange={(event) => filter({ kind: event.target.value })}>
            <option value="">{labels.allKinds}</option>
            <option value="original">{labels.favoriteOriginal}</option>
            <option value="translated">{labels.favoriteTranslated}</option>
          </Select>
        </div>
      </div>
      <PagedList labels={labels} result={favorites} page={page} setPage={setPage} waiting={waiting} icon={Star} empty={
        <>
          <strong className="text-sm">{filtered ? labels.historySearchEmpty : labels.noFavorites}</strong>
          {filtered ? (
            <Button variant="ghost" size="sm" onClick={() => filter({ ...defaults, query: "" })}>{labels.viewAll}</Button>
          ) : <p className="mt-1 text-sm text-muted-foreground">{labels.saveOriginalHint}</p>}
        </>
      }>
        {favorites.data?.items.map((item) => <RecordRow key={item.id} item={item} selected />)}
      </PagedList>
    </section>
  );
}
