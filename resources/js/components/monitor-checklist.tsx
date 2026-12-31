import { useState } from 'react';

import { SearchInput } from '@/components/search-input';
import { Checkbox } from '@/components/ui/checkbox';
import { WindowedList } from '@/components/windowed-list';
import { t } from '@/lib/i18n';
import { matchesMonitor } from '@/lib/monitors';
import type { MonitorOption } from '@/types';

/** The list gets a search field, and scrolls by itself, once it is longer than this. */
const SEARCH_FROM = 8;
/** What a monitor measures in the list, until it has been drawn. */
const OPTION_HEIGHT = 36;

interface Props {
    monitors: MonitorOption[];
    selected: string[];
    onChange: (selected: string[]) => void;
}

/** Monitors to tick one by one, a group at a time, or everything a search finds at once. */
export function MonitorChecklist({ monitors, selected, onChange }: Props) {
    const [query, setQuery] = useState('');
    const picked = new Set(selected);
    const isSearching = query.trim() !== '';
    const listed = isSearching ? monitors.filter((monitor) => matchesMonitor(monitor, query)) : monitors;
    const isLong = monitors.length > SEARCH_FROM;

    function toggle(ids: string[], checked: boolean) {
        const toggled = new Set(ids);

        onChange(
            checked ? [...selected, ...ids.filter((id) => !picked.has(id))] : selected.filter((id) => !toggled.has(id)),
        );
    }

    const runs = groupRuns(listed);
    const lists = runs.map(({ name, members }, index) => {
        const options = (
            <WindowedList
                key={name ?? ''}
                items={members}
                total={listed.length}
                startsBelow={index > 0}
                rowHeight={OPTION_HEIGHT}
                rowsClassName="grid grid-cols-1 gap-1"
            >
                {(monitor) => (
                    <div role="listitem" key={monitor.id}>
                        <label className="flex cursor-pointer items-center gap-3 rounded-md px-2 py-2 hover:bg-accent">
                            <Checkbox
                                checked={picked.has(monitor.id)}
                                onCheckedChange={(checked) => toggle([monitor.id], checked === true)}
                            />
                            <span className="truncate text-sm font-medium">{monitor.name}</span>
                            <span className="shrink-0 font-mono text-xs text-subtle">
                                {t(`monitors.kind.${monitor.kind}`)}
                            </span>
                        </label>
                    </div>
                )}
            </WindowedList>
        );

        if (runs.length === 1 && name === null) {
            return options;
        }

        const ids = members.map((monitor) => monitor.id);
        const isAllSelected = ids.every((id) => picked.has(id));
        const label = name ?? t('monitors.checklist.ungrouped');

        return (
            <div key={name ?? ''} role="group" aria-label={label} className="grid grid-cols-1 gap-1">
                <div className="flex items-center justify-between gap-3 px-2">
                    <span className="truncate text-xs font-medium tracking-wide text-subtle uppercase">{label}</span>
                    {name !== null && (
                        <ToggleAll
                            label={t(
                                isAllSelected ? 'monitors.checklist.clearGroup' : 'monitors.checklist.selectGroup',
                            )}
                            description={t(
                                isAllSelected
                                    ? 'monitors.checklist.clearGroupLabel'
                                    : 'monitors.checklist.selectGroupLabel',
                                { name },
                            )}
                            onClick={() => toggle(ids, !isAllSelected)}
                        />
                    )}
                </div>
                {options}
            </div>
        );
    });

    if (!isLong) {
        return <div className="grid grid-cols-1 gap-4">{lists}</div>;
    }

    const ids = listed.map((monitor) => monitor.id);
    const isAllSelected = ids.every((id) => picked.has(id));

    return (
        <div className="grid min-w-0 grid-cols-1 gap-2">
            <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
                <SearchInput
                    label={t('monitors.checklist.search')}
                    value={query}
                    onChange={setQuery}
                    // Enter would otherwise save the whole form.
                    onKeyDown={(event) => event.key === 'Enter' && event.preventDefault()}
                    className="w-64"
                />
                <span className="text-xs text-muted-foreground tabular-nums" aria-live="polite">
                    {t('monitors.checklist.selected', { count: selected.length, total: monitors.length })}
                </span>
                {ids.length > 0 && (
                    <span className="ml-auto">
                        <ToggleAll
                            label={t(toggleAllLabel(isSearching, isAllSelected), { count: ids.length })}
                            onClick={() => toggle(ids, !isAllSelected)}
                        />
                    </span>
                )}
            </div>
            {/* Relative, or the hidden inputs of the checkboxes make the whole page as long as the list. */}
            <div className="relative grid max-h-96 grid-cols-1 gap-4 overflow-y-auto rounded-md border p-1">
                {listed.length === 0 ? (
                    <p className="px-2 py-2 text-sm text-muted-foreground">{t('monitors.noMatch')}</p>
                ) : (
                    lists
                )}
            </div>
        </div>
    );
}

function toggleAllLabel(isSearching: boolean, isAllSelected: boolean) {
    if (isSearching) {
        return isAllSelected ? 'monitors.checklist.clearMatches' : 'monitors.checklist.selectMatches';
    }

    return isAllSelected ? 'monitors.checklist.clearAll' : 'monitors.checklist.selectAll';
}

/** The groups by name, each with its monitors, and the monitors in none of them last. */
function groupRuns(monitors: MonitorOption[]): { name: string | null; members: MonitorOption[] }[] {
    const runs = new Map<string | null, MonitorOption[]>();

    for (const monitor of monitors) {
        const run = runs.get(monitor.group);

        if (run) {
            run.push(monitor);
        } else {
            runs.set(monitor.group, [monitor]);
        }
    }

    return [...runs]
        .map(([name, members]) => ({ name, members }))
        .sort((a, b) => {
            if (a.name === null || b.name === null) {
                return a.name === null ? 1 : -1;
            }

            return a.name.localeCompare(b.name, undefined, { sensitivity: 'base' });
        });
}

function ToggleAll({ label, description, onClick }: { label: string; description?: string; onClick: () => void }) {
    return (
        <button
            type="button"
            onClick={onClick}
            aria-label={description}
            className="shrink-0 rounded-sm text-xs font-medium text-brand outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
        >
            {label}
        </button>
    );
}
