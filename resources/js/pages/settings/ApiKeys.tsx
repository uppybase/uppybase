import { Time } from '@/components/time';
import { Link, router, useForm } from '@inertiajs/react';
import { BookOpen, KeyRound, Plus, RefreshCw } from 'lucide-react';
import { useState, type FormEvent, type ReactNode } from 'react';

import { CopyField } from '@/components/copy-field';
import { Field } from '@/components/field';
import { Segmented } from '@/components/segmented';
import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
    AlertDialogTrigger,
} from '@/components/ui/alert-dialog';
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogClose,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
    DialogTrigger,
} from '@/components/ui/dialog';
import { Label } from '@/components/ui/label';
import { AppLayout } from '@/layouts/app-layout';
import { SettingsLayout } from '@/layouts/settings-layout';

import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { ApiAccess, ApiKey } from '@/types';

type Owner = 'team' | 'personal';
type Lifetime = '30_days' | '90_days' | '1_year' | 'never';

interface NewKey {
    name: string;
    token: string;
}

interface Props {
    personal_keys: ApiKey[];
    team_keys: ApiKey[];
    member_keys: ApiKey[];
    can_manage_team_keys: boolean;
}

const lifetimes = (['30_days', '90_days', '1_year', 'never'] as const).map((value) => ({
    value,
    label: t(`apiKeys.lifetime.${value}`),
}));

export default function ApiKeys({ personal_keys, team_keys, member_keys, can_manage_team_keys }: Props) {
    return (
        <SettingsLayout
            title={t('apiKeys.title')}
            description={t('apiKeys.description')}
            action={<NewKeyDialog isAdmin={can_manage_team_keys} />}
        >
            {can_manage_team_keys && (
                <KeyList
                    title={t('apiKeys.team.title')}
                    description={t('apiKeys.team.description')}
                    empty={t('apiKeys.team.empty')}
                    keys={team_keys}
                    canRotate
                />
            )}
            <KeyList
                title={t('apiKeys.personal.title')}
                description={t('apiKeys.personal.description')}
                empty={t('apiKeys.personal.empty')}
                keys={personal_keys}
                canRotate
            />
            {can_manage_team_keys && member_keys.length > 0 && (
                <KeyList
                    title={t('apiKeys.members.title')}
                    description={t('apiKeys.members.description')}
                    empty=""
                    keys={member_keys}
                    canRotate={false}
                />
            )}
            <Link
                href="/settings/api-reference"
                className="inline-flex w-fit items-center gap-1.5 text-sm text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
            >
                <BookOpen className="size-4" /> {t('apiKeys.referenceLink')}
            </Link>
        </SettingsLayout>
    );
}

ApiKeys.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function KeyList({
    title,
    description,
    empty,
    keys,
    canRotate,
}: {
    title: string;
    description: string;
    empty: string;
    keys: ApiKey[];
    canRotate: boolean;
}) {
    return (
        <section className="grid gap-3">
            <div className="grid gap-1">
                <h2 className="text-sm font-semibold">{title}</h2>
                <p className="text-sm text-muted-foreground">{description}</p>
            </div>
            {keys.length === 0 ? (
                <div className="flex items-center gap-3 rounded-xl border border-dashed px-5 py-6">
                    <span className="flex size-9 items-center justify-center rounded-full bg-brand-soft text-brand">
                        <KeyRound className="size-4" />
                    </span>
                    <p className="text-sm text-muted-foreground">{empty}</p>
                </div>
            ) : (
                <ul className="divide-y rounded-xl border bg-card">
                    {keys.map((key) => (
                        <KeyRow key={key.id} apiKey={key} canRotate={canRotate} />
                    ))}
                </ul>
            )}
        </section>
    );
}

function KeyRow({ apiKey, canRotate }: { apiKey: ApiKey; canRotate: boolean }) {
    const isExpired = apiKey.expires_at !== null && new Date(apiKey.expires_at).getTime() <= Date.now();

    return (
        <li className={cn('flex flex-wrap items-center gap-4 px-5 py-4', isExpired && 'opacity-70')}>
            <span className="flex size-9 items-center justify-center rounded-lg bg-surface-raised text-muted-foreground">
                <KeyRound className="size-4" />
            </span>
            <div className="grid min-w-0 flex-1 gap-1">
                <div className="flex flex-wrap items-center gap-2">
                    <span className="truncate font-medium">{apiKey.name}</span>
                    <span className="rounded-full border px-2 py-0.5 text-xs text-muted-foreground">
                        {t(`apiKeys.access.${apiKey.access}`)}
                    </span>
                </div>
                <div className="flex flex-wrap gap-x-3 font-mono text-xs text-muted-foreground">
                    <span>{apiKey.token_prefix}…</span>
                    {apiKey.last_used_at ? (
                        <Time value={apiKey.last_used_at} format="relative" className="text-subtle">
                            {(time) => t('apiKeys.lastUsed', { time })}
                        </Time>
                    ) : (
                        <span className="text-subtle">{t('apiKeys.neverUsed')}</span>
                    )}
                    {apiKey.expires_at === null ? (
                        <span className="text-subtle">{t('apiKeys.neverExpires')}</span>
                    ) : (
                        <Time
                            value={apiKey.expires_at}
                            format="relative"
                            className={isExpired ? 'text-destructive' : 'text-subtle'}
                        >
                            {(time) => t(isExpired ? 'apiKeys.expired' : 'apiKeys.expires', { time })}
                        </Time>
                    )}
                    {apiKey.created_by && (
                        <span className="text-subtle">{t('apiKeys.createdBy', { name: apiKey.created_by.name })}</span>
                    )}
                    {apiKey.user && (
                        <span className="text-subtle">{t('apiKeys.ownedBy', { name: apiKey.user.name })}</span>
                    )}
                </div>
            </div>
            <div className="flex gap-2">
                {canRotate && <RotateKeyDialog apiKey={apiKey} />}
                <DeleteKey apiKey={apiKey} />
            </div>
        </li>
    );
}

function NewKeyDialog({ isAdmin }: { isAdmin: boolean }) {
    const [open, setOpen] = useState(false);
    const [created, setCreated] = useState<NewKey | null>(null);
    const blank = {
        name: '',
        owner: (isAdmin ? 'team' : 'personal') as Owner,
        access: 'read' as ApiAccess,
        lifetime: '90_days' as Lifetime,
    };
    const form = useForm(blank);

    const owners = (['team', 'personal'] as const).map((value) => ({ value, label: t(`apiKeys.owner.${value}`) }));
    const accesses = (['read', 'write', 'maintenance'] as const).map((value) => ({
        value,
        label: t(`apiKeys.access.${value}`),
    }));

    function submit(event: FormEvent) {
        event.preventDefault();

        form.post('/settings/api-keys', {
            preserveScroll: true,
            // The token only exists in this response, so the dialog stays open to show it.
            onSuccess: (page) => setCreated((page.flash as { apiKey?: NewKey }).apiKey ?? null),
        });
    }

    function toggle(next: boolean) {
        setOpen(next);

        if (!next) {
            setCreated(null);
            // A successful submit makes the sent values the form's defaults, so reset() would bring them back...
            form.setData(blank);
            form.clearErrors();
        }
    }

    return (
        <Dialog open={open} onOpenChange={toggle}>
            <DialogTrigger asChild>
                <Button size="sm">
                    <Plus /> {t('apiKeys.new')}
                </Button>
            </DialogTrigger>
            <DialogContent>
                <DialogHeader>
                    <DialogTitle>{t('apiKeys.createTitle')}</DialogTitle>
                    <DialogDescription>
                        {created ? t('apiKeys.created', { name: created.name }) : t('apiKeys.createDescription')}
                    </DialogDescription>
                </DialogHeader>

                {created ? (
                    <TokenReveal token={created.token} />
                ) : (
                    <form onSubmit={submit} className="grid gap-5">
                        <Field
                            name="name"
                            label={t('apiKeys.name')}
                            placeholder={t('apiKeys.namePlaceholder')}
                            value={form.data.name}
                            error={form.errors.name}
                            onChange={(event) => form.setData('name', event.target.value)}
                            autoFocus
                            required
                        />
                        {isAdmin && (
                            <Choice label={t('apiKeys.owner.label')} error={form.errors.owner}>
                                <Segmented<Owner>
                                    label={t('apiKeys.owner.label')}
                                    value={form.data.owner}
                                    options={owners}
                                    onChange={(owner) => form.setData('owner', owner)}
                                />
                                <p className="text-xs text-muted-foreground">
                                    {t(`apiKeys.${form.data.owner}.description`)}
                                </p>
                            </Choice>
                        )}
                        <Choice label={t('apiKeys.access.label')} error={form.errors.access}>
                            {isAdmin ? (
                                <Segmented<ApiAccess>
                                    label={t('apiKeys.access.label')}
                                    value={form.data.access}
                                    options={accesses}
                                    onChange={(access) => form.setData('access', access)}
                                />
                            ) : (
                                <p className="text-sm text-muted-foreground">{t('apiKeys.access.viewerHint')}</p>
                            )}
                            {form.data.access === 'maintenance' && (
                                <p className="text-xs text-muted-foreground">{t('apiKeys.access.maintenanceHint')}</p>
                            )}
                        </Choice>
                        <Choice label={t('apiKeys.lifetime.label')} error={form.errors.lifetime}>
                            <Segmented<Lifetime>
                                label={t('apiKeys.lifetime.label')}
                                value={form.data.lifetime}
                                options={lifetimes}
                                onChange={(lifetime) => form.setData('lifetime', lifetime)}
                            />
                        </Choice>
                        <DialogFooter>
                            <DialogClose asChild>
                                <Button type="button" variant="ghost">
                                    {t('apiKeys.cancel')}
                                </Button>
                            </DialogClose>
                            <Button type="submit" disabled={form.processing}>
                                {t('apiKeys.create')}
                            </Button>
                        </DialogFooter>
                    </form>
                )}
            </DialogContent>
        </Dialog>
    );
}

function TokenReveal({ token }: { token: string }) {
    return (
        <>
            <CopyField value={token} />
            <div className="grid gap-2">
                <span className="text-xs font-medium tracking-wide text-subtle uppercase">{t('apiKeys.example')}</span>
                <CopyField
                    multiline
                    label={t('apiKeys.copyExample')}
                    value={`curl ${window.location.origin}/api/v1/monitors \\\n  -H "Authorization: Bearer ${token}"`}
                />
            </div>
            <DialogFooter>
                <DialogClose asChild>
                    <Button>{t('settings.done')}</Button>
                </DialogClose>
            </DialogFooter>
        </>
    );
}

function RotateKeyDialog({ apiKey }: { apiKey: ApiKey }) {
    const [open, setOpen] = useState(false);
    const [rotated, setRotated] = useState<NewKey | null>(null);
    const blank = { lifetime: '90_days' as Lifetime };
    const form = useForm(blank);

    function submit(event: FormEvent) {
        event.preventDefault();

        form.post(`/settings/api-keys/${apiKey.id}/rotation`, {
            preserveScroll: true,
            onSuccess: (page) => setRotated((page.flash as { apiKey?: NewKey }).apiKey ?? null),
        });
    }

    function toggle(next: boolean) {
        setOpen(next);

        if (!next) {
            setRotated(null);
            form.setData(blank);
            form.clearErrors();
        }
    }

    return (
        <Dialog open={open} onOpenChange={toggle}>
            <DialogTrigger asChild>
                <Button variant="outline" size="sm">
                    <RefreshCw /> {t('apiKeys.rotate.button')}
                </Button>
            </DialogTrigger>
            <DialogContent>
                <DialogHeader>
                    <DialogTitle>{t('apiKeys.rotate.title', { name: apiKey.name })}</DialogTitle>
                    <DialogDescription>
                        {rotated ? t('apiKeys.created', { name: rotated.name }) : t('apiKeys.rotate.description')}
                    </DialogDescription>
                </DialogHeader>

                {rotated ? (
                    <TokenReveal token={rotated.token} />
                ) : (
                    <form onSubmit={submit} className="grid gap-5">
                        <Choice label={t('apiKeys.lifetime.label')} error={form.errors.lifetime}>
                            <Segmented<Lifetime>
                                label={t('apiKeys.lifetime.label')}
                                value={form.data.lifetime}
                                options={lifetimes}
                                onChange={(lifetime) => form.setData('lifetime', lifetime)}
                            />
                        </Choice>
                        <DialogFooter>
                            <DialogClose asChild>
                                <Button type="button" variant="ghost">
                                    {t('apiKeys.cancel')}
                                </Button>
                            </DialogClose>
                            <Button type="submit" disabled={form.processing}>
                                {t('apiKeys.rotate.submit')}
                            </Button>
                        </DialogFooter>
                    </form>
                )}
            </DialogContent>
        </Dialog>
    );
}

function Choice({ label, error, children }: { label: string; error?: string; children: ReactNode }) {
    return (
        <div className="grid gap-2">
            <Label>{label}</Label>
            <div className="grid justify-items-start gap-2">{children}</div>
            {error && <p className="text-sm text-destructive">{error}</p>}
        </div>
    );
}

function DeleteKey({ apiKey }: { apiKey: ApiKey }) {
    return (
        <AlertDialog>
            <AlertDialogTrigger asChild>
                <Button variant="outline" size="sm">
                    {t('apiKeys.delete')}
                </Button>
            </AlertDialogTrigger>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>{t('apiKeys.confirmTitle', { name: apiKey.name })}</AlertDialogTitle>
                    <AlertDialogDescription>{t('apiKeys.confirmDescription')}</AlertDialogDescription>
                </AlertDialogHeader>
                <AlertDialogFooter>
                    <AlertDialogCancel>{t('apiKeys.cancel')}</AlertDialogCancel>
                    <AlertDialogAction onClick={() => router.delete(`/settings/api-keys/${apiKey.id}`)}>
                        {t('apiKeys.confirm')}
                    </AlertDialogAction>
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}
