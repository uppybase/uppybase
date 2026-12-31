import { useState } from 'react';

import { SearchInput } from '@/components/search-input';
import { Checkbox } from '@/components/ui/checkbox';
import { WindowedList } from '@/components/windowed-list';
import { t } from '@/lib/i18n';
import { matchesWords } from '@/lib/search';
import type { PageOption } from '@/types/announcements';

/** The list gets a search field, and scrolls by itself, once it is longer than this. */
const SEARCH_FROM = 8;
/** What a page measures in the list, until it has been drawn. */
const OPTION_HEIGHT = 36;

interface Props {
    pages: PageOption[];
    selected: string[];
    onChange: (selected: string[]) => void;
}

/** Status pages to tick one by one, or everything a search finds at once. */
export function PageChecklist({ pages, selected, onChange }: Props) {
    const [query, setQuery] = useState('');
    const [pickedAtFirst] = useState(() => new Set(selected));
    const picked = new Set(selected);
    const isSearching = query.trim() !== '';
    const listed = pages
        .filter((page) => matchesWords(query, [page.name, page.slug, page.custom_domain]))
        // What was picked beforehand comes first, so it can be checked without going through the whole list.
        .sort((a, b) => Number(pickedAtFirst.has(b.id)) - Number(pickedAtFirst.has(a.id)));
    const isAllSelected = listed.every((page) => picked.has(page.id));

    function toggle(ids: string[], checked: boolean) {
        const next = new Set(picked);
        ids.forEach((id) => (checked ? next.add(id) : next.delete(id)));
        onChange([...next]);
    }

    return (
        <div className="grid min-w-0 grid-cols-1 gap-2">
            {pages.length > SEARCH_FROM && (
                <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
                    <SearchInput
                        label={t('statusPages.shared.form.search')}
                        value={query}
                        onChange={setQuery}
                        // Enter would otherwise post the announcement.
                        onKeyDown={(event) => event.key === 'Enter' && event.preventDefault()}
                        className="w-64"
                    />
                    <span className="text-xs text-muted-foreground tabular-nums" aria-live="polite">
                        {t('statusPages.shared.form.selected', { count: selected.length, total: pages.length })}
                    </span>
                    {listed.length > 0 && (
                        <button
                            type="button"
                            onClick={() =>
                                toggle(
                                    listed.map((page) => page.id),
                                    !isAllSelected,
                                )
                            }
                            className="ml-auto shrink-0 rounded-sm text-xs font-medium text-brand outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                        >
                            {t(toggleAllLabel(isSearching, isAllSelected), { count: listed.length })}
                        </button>
                    )}
                </div>
            )}
            {/* Relative, or the hidden inputs of the checkboxes make the whole page as long as the list. */}
            <div className="relative max-h-96 overflow-y-auto rounded-md border p-1">
                {listed.length === 0 ? (
                    <p className="px-2 py-2 text-sm text-muted-foreground">{t('statusPages.shared.form.noMatch')}</p>
                ) : (
                    <WindowedList items={listed} rowHeight={OPTION_HEIGHT} rowsClassName="grid grid-cols-1 gap-1">
                        {(page) => (
                            <div role="listitem" key={page.id}>
                                <label className="flex cursor-pointer items-center gap-3 rounded-md px-2 py-2 hover:bg-accent">
                                    <Checkbox
                                        checked={picked.has(page.id)}
                                        onCheckedChange={(checked) => toggle([page.id], checked === true)}
                                    />
                                    <span className="truncate text-sm font-medium">{page.name}</span>
                                    <span className="truncate font-mono text-xs text-subtle max-sm:hidden">
                                        {page.custom_domain ?? `/status/${page.slug}`}
                                    </span>
                                    {!page.published && <DraftBadge />}
                                </label>
                            </div>
                        )}
                    </WindowedList>
                )}
            </div>
        </div>
    );
}

export function DraftBadge() {
    return (
        <span className="shrink-0 rounded-full border px-1.5 text-[11px] text-muted-foreground">
            {t('statusPages.draft')}
        </span>
    );
}

function toggleAllLabel(isSearching: boolean, isAllSelected: boolean) {
    if (isSearching) {
        return isAllSelected ? 'statusPages.shared.form.clearMatches' : 'statusPages.shared.form.selectMatches';
    }

    return isAllSelected ? 'statusPages.shared.form.clearAll' : 'statusPages.shared.form.selectAll';
}
