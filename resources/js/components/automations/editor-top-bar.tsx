import { Link } from '@inertiajs/react';
import {
    Check,
    ChevronLeft,
    CircleAlert,
    CloudOff,
    FlaskConical,
    History,
    LoaderCircle,
    MoreHorizontal,
    Rocket,
    Settings2,
    TriangleAlert,
} from 'lucide-react';
import { useState, type ReactNode } from 'react';

import { issueText } from '@/components/automations/flow-canvas';
import { Logo } from '@/components/logo';
import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
} from '@/components/ui/alert-dialog';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuLabel,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Label } from '@/components/ui/label';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { Switch } from '@/components/ui/switch';
import { WithTooltip } from '@/components/ui/tooltip';
import type { SaveState } from '@/hooks/use-autosave';
import { nodeTitle, plural } from '@/lib/automations';
import { formatRelative } from '@/lib/format';
import { t } from '@/lib/i18n';
import { CountInput, LimitToggle } from '@/components/limit-field';
import { cn } from '@/lib/utils';
import type { GraphIssue, GraphNode, VersionSummary } from '@/types/automations';

export function EditorTopBar({ children }: { children: ReactNode }) {
    return (
        <header className="flex h-14 shrink-0 items-center gap-2 border-b bg-background px-3 sm:px-4">
            <Link
                href="/automations"
                className="flex items-center gap-1 rounded-md py-1 pr-2 pl-1 text-muted-foreground outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
                aria-label={t('automations.editor.back')}
            >
                <ChevronLeft className="size-4" />
                <Logo className="size-5" />
            </Link>
            <div className="h-5 w-px bg-border" />
            {children}
        </header>
    );
}

/** The flow's name, edited where it is shown. */
export function NameField({
    value,
    error,
    readOnly = false,
    onChange,
}: {
    value: string;
    error?: string;
    readOnly?: boolean;
    onChange: (name: string) => void;
}) {
    return (
        <WithTooltip label={error}>
            <input
                value={value}
                readOnly={readOnly}
                onChange={(event) => onChange(event.target.value)}
                onKeyDown={(event) => event.key === 'Enter' && event.currentTarget.blur()}
                aria-label={t('automations.editor.name')}
                aria-invalid={Boolean(error)}
                placeholder={t('automations.editor.namePlaceholder')}
                size={Math.max(8, Math.min(40, value.length + 1))}
                className="min-w-0 truncate rounded-md border border-transparent bg-transparent px-2 py-1 text-[15px] font-semibold outline-none hover:border-border focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 aria-invalid:border-destructive"
            />
        </WithTooltip>
    );
}

export function VersionStatus({
    publishedNumber,
    hasChanges,
}: {
    publishedNumber: number | null;
    hasChanges: boolean;
}) {
    if (publishedNumber === null) {
        return (
            <span className="rounded-full border border-dashed px-2 py-0.5 text-xs text-muted-foreground">
                {t('automations.status.draft')}
            </span>
        );
    }

    return (
        <span className="flex items-center gap-1.5 text-xs">
            <span className="flex items-center gap-1.5 rounded-full bg-status-up/12 px-2 py-0.5 font-medium text-status-up">
                <span className="size-1.5 rounded-full bg-status-up" />
                {t('automations.status.live', { version: publishedNumber })}
            </span>
            {hasChanges && (
                <span className="rounded-full bg-status-degraded/12 px-2 py-0.5 font-medium text-status-degraded max-xl:hidden">
                    {t('automations.status.unpublished')}
                </span>
            )}
        </span>
    );
}

export function SaveIndicator({ state, onRetry }: { state: SaveState; onRetry: () => void }) {
    const content: Record<SaveState, ReactNode> = {
        saved: (
            <>
                <Check className="size-3.5" /> {t('automations.save.saved')}
            </>
        ),
        pending: t('automations.save.pending'),
        saving: (
            <>
                <LoaderCircle className="size-3.5 animate-spin motion-reduce:animate-none" />{' '}
                {t('automations.save.saving')}
            </>
        ),
        invalid: (
            <>
                <CircleAlert className="size-3.5" /> {t('automations.save.invalid')}
            </>
        ),
        failed: (
            <button
                type="button"
                onClick={onRetry}
                className="flex items-center gap-1 underline-offset-2 hover:underline"
            >
                <CloudOff className="size-3.5" /> {t('automations.save.failed')}
            </button>
        ),
    };

    return (
        <span
            role="status"
            className={cn(
                'flex items-center gap-1 text-xs whitespace-nowrap text-subtle transition-colors max-md:hidden',
                (state === 'failed' || state === 'invalid') && 'text-destructive',
            )}
        >
            {content[state]}
        </span>
    );
}

export function IssuesButton({
    issues,
    nodes,
    reachesNobody = false,
    onFocus,
}: {
    issues: GraphIssue[];
    nodes: GraphNode[];
    /** No channel is turned on, so a step that sends to the monitor's own channels reaches nobody. */
    reachesNobody?: boolean;
    onFocus: (nodeId: string) => void;
}) {
    const [open, setOpen] = useState(false);

    if (issues.length === 0 && reachesNobody) {
        return (
            <WithTooltip label={t('automations.issues.nobodyHint')}>
                <Button variant="ghost" size="sm" className="text-status-degraded hover:text-status-degraded" asChild>
                    <Link href="/notifications/create">
                        <TriangleAlert /> {t('automations.issues.nobody')}
                    </Link>
                </Button>
            </WithTooltip>
        );
    }

    if (issues.length === 0) {
        return (
            <span className="flex items-center gap-1 px-2 text-xs text-subtle max-lg:hidden">
                <Check className="size-3.5 text-status-up" /> {t('automations.issues.none')}
            </span>
        );
    }

    return (
        <Popover open={open} onOpenChange={setOpen}>
            <PopoverTrigger asChild>
                <Button variant="ghost" size="sm" className="text-destructive hover:text-destructive">
                    <TriangleAlert /> {plural('automations.issues.count', issues.length)}
                </Button>
            </PopoverTrigger>
            <PopoverContent align="end" className="w-80 p-1.5">
                <p className="px-2 pt-1 pb-2 text-xs text-muted-foreground">{t('automations.issues.intro')}</p>
                <ul className="grid gap-0.5">
                    {issues.map((issue, index) => {
                        const node = nodes.find((candidate) => candidate.id === issue.node_id);

                        return (
                            <li key={index}>
                                <button
                                    type="button"
                                    disabled={!node}
                                    onClick={() => {
                                        setOpen(false);
                                        onFocus(node!.id);
                                    }}
                                    className="flex w-full items-start gap-2 rounded-md px-2 py-1.5 text-left text-sm outline-none enabled:hover:bg-accent focus-visible:bg-accent"
                                >
                                    <TriangleAlert className="mt-0.5 size-3.5 shrink-0 text-destructive" />
                                    <span className="grid gap-0.5">
                                        <span>{issueText(issue)}</span>
                                        {node && (
                                            <span className="text-xs text-muted-foreground">
                                                {nodeTitle(node.type)}
                                            </span>
                                        )}
                                    </span>
                                </button>
                            </li>
                        );
                    })}
                </ul>
            </PopoverContent>
        </Popover>
    );
}

export function VersionsMenu({
    versions,
    published,
    onRestore,
}: {
    versions: VersionSummary[];
    published: number | null;
    onRestore: (version: VersionSummary) => void;
}) {
    const [confirming, setConfirming] = useState<VersionSummary | null>(null);

    return (
        <>
            <DropdownMenu>
                <WithTooltip label={t('automations.versions.label')}>
                    <DropdownMenuTrigger asChild>
                        <Button variant="ghost" size="icon-sm" aria-label={t('automations.versions.label')}>
                            <History />
                        </Button>
                    </DropdownMenuTrigger>
                </WithTooltip>
                <DropdownMenuContent align="end" className="w-72">
                    <DropdownMenuLabel>{t('automations.versions.label')}</DropdownMenuLabel>
                    {versions.length === 0 && (
                        <p className="px-2 pb-2 text-sm text-muted-foreground">{t('automations.versions.empty')}</p>
                    )}
                    {versions.map((version) => (
                        <DropdownMenuItem
                            key={version.id}
                            onSelect={() => setConfirming(version)}
                            className="items-start"
                        >
                            <span className="grid flex-1 gap-0.5">
                                <span className="flex items-center gap-2 font-medium">
                                    {t('automations.versions.number', { version: version.number })}
                                    {version.number === published && (
                                        <span className="rounded-full bg-status-up/12 px-1.5 text-[11px] text-status-up">
                                            {t('automations.versions.live')}
                                        </span>
                                    )}
                                </span>
                                <span className="text-xs text-muted-foreground">
                                    {version.published_by
                                        ? t('automations.versions.byWhen', {
                                              name: version.published_by,
                                              time: formatRelative(version.published_at),
                                          })
                                        : formatRelative(version.published_at)}
                                </span>
                            </span>
                            <span className="self-center text-xs text-muted-foreground">
                                {t('automations.versions.restore')}
                            </span>
                        </DropdownMenuItem>
                    ))}
                    {versions.length > 0 && (
                        <>
                            <DropdownMenuSeparator />
                            <p className="px-2 py-1.5 text-xs text-muted-foreground">
                                {t('automations.versions.hint')}
                            </p>
                        </>
                    )}
                </DropdownMenuContent>
            </DropdownMenu>

            <AlertDialog open={confirming !== null} onOpenChange={(open) => !open && setConfirming(null)}>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>
                            {t('automations.versions.confirmTitle', { version: confirming?.number ?? '' })}
                        </AlertDialogTitle>
                        <AlertDialogDescription>{t('automations.versions.confirmDescription')}</AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel>{t('automations.cancel')}</AlertDialogCancel>
                        <AlertDialogAction onClick={() => confirming && onRestore(confirming)}>
                            {t('automations.versions.confirm')}
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </>
    );
}

export interface FlowSettings {
    description: string;
    stopOnResolve: boolean;
    maxAlertsPerRun: number | null;
    maxRunsPerHour: number | null;
}

export const defaultFlowLimits = { maxAlertsPerRun: 50, maxRunsPerHour: 200 };

export function SettingsPopover({
    settings,
    onChange,
}: {
    settings: FlowSettings;
    onChange: (settings: FlowSettings) => void;
}) {
    const update = (changes: Partial<FlowSettings>) => onChange({ ...settings, ...changes });
    const [lastLimits, setLastLimits] = useState({
        maxAlertsPerRun: settings.maxAlertsPerRun ?? defaultFlowLimits.maxAlertsPerRun,
        maxRunsPerHour: settings.maxRunsPerHour ?? defaultFlowLimits.maxRunsPerHour,
    });

    function setLimit(key: keyof typeof lastLimits, value: number) {
        setLastLimits((current) => ({ ...current, [key]: value }));
        update({ [key]: value });
    }

    return (
        <Popover>
            <WithTooltip label={t('automations.settings.label')}>
                <PopoverTrigger asChild>
                    <Button variant="ghost" size="icon-sm" aria-label={t('automations.settings.label')}>
                        <Settings2 />
                    </Button>
                </PopoverTrigger>
            </WithTooltip>
            <PopoverContent align="end" className="grid w-96 gap-4 p-4">
                <div className="grid gap-2">
                    <Label htmlFor="automation-description">{t('automations.settings.description')}</Label>
                    <textarea
                        id="automation-description"
                        value={settings.description}
                        rows={3}
                        onChange={(event) => update({ description: event.target.value })}
                        placeholder={t('automations.settings.descriptionPlaceholder')}
                        className="w-full resize-y rounded-md border border-input bg-transparent px-3 py-2 text-sm shadow-xs outline-none placeholder:text-muted-foreground focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 dark:bg-input/30"
                    />
                </div>
                <label className="flex items-start gap-3">
                    <Checkbox
                        className="mt-0.5"
                        checked={settings.stopOnResolve}
                        onCheckedChange={(checked) => update({ stopOnResolve: checked === true })}
                    />
                    <span className="grid gap-1">
                        <span className="text-sm font-medium">{t('automations.settings.stopOnResolve')}</span>
                        <span className="text-xs text-muted-foreground">
                            {t('automations.settings.stopOnResolveHint')}
                        </span>
                        <span className="text-xs text-muted-foreground">
                            {t('automations.settings.stopOnResolvePublish')}
                        </span>
                    </span>
                </label>
                <div className="grid gap-4 border-t pt-4">
                    <div className="grid gap-0.5">
                        <h3 className="text-sm font-semibold">{t('automations.settings.limits')}</h3>
                        <p className="text-xs text-muted-foreground">{t('automations.settings.limitsHint')}</p>
                    </div>
                    <LimitToggle
                        title={t('automations.settings.alertsPerRun')}
                        description={t('automations.settings.alertsPerRunHint')}
                        enabled={settings.maxAlertsPerRun !== null}
                        onEnabledChange={(enabled) =>
                            update({ maxAlertsPerRun: enabled ? lastLimits.maxAlertsPerRun : null })
                        }
                    >
                        <span>{t('automations.settings.alertsPerRunBefore')}</span>
                        <CountInput
                            value={settings.maxAlertsPerRun ?? lastLimits.maxAlertsPerRun}
                            max={10_000}
                            label={t('automations.settings.alertsPerRun')}
                            onChange={(value) => setLimit('maxAlertsPerRun', value)}
                        />
                        <span>{t('automations.settings.alertsPerRunAfter')}</span>
                    </LimitToggle>
                    <LimitToggle
                        title={t('automations.settings.runsPerHour')}
                        description={t('automations.settings.runsPerHourHint')}
                        enabled={settings.maxRunsPerHour !== null}
                        onEnabledChange={(enabled) =>
                            update({ maxRunsPerHour: enabled ? lastLimits.maxRunsPerHour : null })
                        }
                    >
                        <span>{t('automations.settings.runsPerHourBefore')}</span>
                        <CountInput
                            value={settings.maxRunsPerHour ?? lastLimits.maxRunsPerHour}
                            max={100_000}
                            label={t('automations.settings.runsPerHour')}
                            onChange={(value) => setLimit('maxRunsPerHour', value)}
                        />
                        <span>{t('automations.settings.runsPerHourAfter')}</span>
                    </LimitToggle>
                </div>
            </PopoverContent>
        </Popover>
    );
}

export function MoreMenu({ automationId, onArchive }: { automationId: string; onArchive: () => void }) {
    const [confirming, setConfirming] = useState(false);

    return (
        <>
            <DropdownMenu>
                <DropdownMenuTrigger asChild>
                    <Button variant="ghost" size="icon-sm" aria-label={t('automations.editor.more')}>
                        <MoreHorizontal />
                    </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                    <DropdownMenuItem asChild>
                        <Link href={`/automations/${automationId}/runs`}>{t('automations.editor.runs')}</Link>
                    </DropdownMenuItem>
                    <DropdownMenuSeparator />
                    <DropdownMenuItem variant="destructive" onSelect={() => setConfirming(true)}>
                        {t('automations.archive.action')}
                    </DropdownMenuItem>
                </DropdownMenuContent>
            </DropdownMenu>
            <ArchiveDialog open={confirming} onOpenChange={setConfirming} onConfirm={onArchive} />
        </>
    );
}

export function ArchiveDialog({
    open,
    onOpenChange,
    onConfirm,
}: {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    onConfirm: () => void;
}) {
    return (
        <AlertDialog open={open} onOpenChange={onOpenChange}>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>{t('automations.archive.title')}</AlertDialogTitle>
                    <AlertDialogDescription>{t('automations.archive.description')}</AlertDialogDescription>
                </AlertDialogHeader>
                <AlertDialogFooter>
                    <AlertDialogCancel>{t('automations.cancel')}</AlertDialogCancel>
                    <AlertDialogAction onClick={onConfirm}>{t('automations.archive.confirm')}</AlertDialogAction>
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}

export function EnabledSwitch({
    name,
    enabled,
    disabledReason,
    onChange,
}: {
    name: string;
    enabled: boolean;
    disabledReason: string | null;
    onChange: (enabled: boolean) => void;
}) {
    return (
        <WithTooltip
            label={disabledReason ?? (enabled ? t('automations.enabled.onHint') : t('automations.enabled.offHint'))}
        >
            <label className="flex items-center gap-2 rounded-md px-2 py-1 text-xs text-muted-foreground">
                <Switch
                    checked={enabled}
                    disabled={disabledReason !== null}
                    onCheckedChange={onChange}
                    aria-label={t('automations.enabled.toggle', { name: name || t('automations.editor.untitled') })}
                />
                <span className="max-lg:sr-only">
                    {enabled ? t('automations.enabled.on') : t('automations.enabled.off')}
                </span>
            </label>
        </WithTooltip>
    );
}

export function TestButton({ active, onClick }: { active: boolean; onClick: () => void }) {
    return (
        <Button variant={active ? 'secondary' : 'outline'} size="sm" onClick={onClick} aria-pressed={active}>
            <FlaskConical /> <span className="max-md:sr-only">{t('automations.test.button')}</span>
        </Button>
    );
}

export function PublishButton({
    issueCount,
    hasChanges,
    publishing,
    onPublish,
}: {
    issueCount: number;
    hasChanges: boolean;
    publishing: boolean;
    onPublish: () => void;
}) {
    const reason =
        issueCount > 0
            ? plural('automations.publish.blocked', issueCount)
            : !hasChanges
              ? t('automations.publish.upToDate')
              : null;

    return (
        <WithTooltip label={reason}>
            {/* A disabled button gets no pointer events, so the tooltip hangs on a wrapper. */}
            <span
                tabIndex={reason ? 0 : undefined}
                className="rounded-md outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50"
            >
                <Button size="sm" disabled={reason !== null || publishing} onClick={onPublish}>
                    {publishing ? <LoaderCircle className="animate-spin" /> : <Rocket />}
                    {t('automations.publish.button')}
                </Button>
            </span>
        </WithTooltip>
    );
}
