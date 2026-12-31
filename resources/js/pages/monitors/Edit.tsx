import { router } from '@inertiajs/react';
import type { ReactNode } from 'react';

import { CopyField } from '@/components/copy-field';
import { ManagedByNotice } from '@/components/managed-by';
import { MonitorForm } from '@/components/monitor-form';
import { Section } from '@/components/section';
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
import { AppLayout } from '@/layouts/app-layout';
import { FormPage } from '@/layouts/form-page';
import { t } from '@/lib/i18n';
import type { Channel, ManagedBy, MonitorEnvironment, MonitorFormData, MonitorGroup } from '@/types';
import type { Tag } from '@/types/tags';

interface Props {
    monitor: MonitorFormData & { id: string };
    paused: boolean;
    pushUrl: string | null;
    tagOptions: Tag[];
    groupOptions: MonitorGroup[];
    environmentOptions: MonitorEnvironment[];
    channels: Channel[];
    managedBy: ManagedBy | null;
}

export default function Edit({
    monitor,
    paused,
    pushUrl,
    tagOptions,
    groupOptions,
    environmentOptions,
    channels,
    managedBy,
}: Props) {
    return (
        <FormPage title={t('monitors.edit.title')} managedBy={managedBy}>
            <div className="grid gap-6">
                {pushUrl && <PushUrl url={pushUrl} />}

                <MonitorForm
                    key={monitor.id}
                    monitor={monitor}
                    tagOptions={tagOptions}
                    groupOptions={groupOptions}
                    environmentOptions={environmentOptions}
                    channels={channels}
                    submitLabel={t('monitors.edit.submit')}
                />

                <section className="divide-y rounded-xl border bg-card">
                    <Action
                        title={t(paused ? 'monitors.danger.resume' : 'monitors.danger.pause')}
                        description={t(
                            paused ? 'monitors.danger.resumeDescription' : 'monitors.danger.pauseDescription',
                        )}
                    >
                        <Button
                            variant="outline"
                            onClick={() =>
                                router.visit(`/monitors/${monitor.id}/pause`, {
                                    method: paused ? 'delete' : 'post',
                                    preserveScroll: true,
                                })
                            }
                        >
                            {t(paused ? 'monitors.danger.resume' : 'monitors.danger.pause')}
                        </Button>
                    </Action>
                    <Action title={t('monitors.danger.delete')} description={t('monitors.danger.deleteDescription')}>
                        <AlertDialog>
                            <AlertDialogTrigger asChild>
                                <Button variant="destructive">{t('monitors.danger.delete')}</Button>
                            </AlertDialogTrigger>
                            <AlertDialogContent>
                                <AlertDialogHeader>
                                    <AlertDialogTitle>
                                        {t('monitors.danger.confirmTitle', { name: monitor.name })}
                                    </AlertDialogTitle>
                                    <AlertDialogDescription>
                                        {t('monitors.danger.confirmDescription')}
                                    </AlertDialogDescription>
                                </AlertDialogHeader>
                                <ManagedByNotice managedBy={managedBy} />
                                <AlertDialogFooter>
                                    <AlertDialogCancel>{t('monitors.cancel')}</AlertDialogCancel>
                                    <AlertDialogAction onClick={() => router.delete(`/monitors/${monitor.id}`)}>
                                        {t('monitors.danger.confirm')}
                                    </AlertDialogAction>
                                </AlertDialogFooter>
                            </AlertDialogContent>
                        </AlertDialog>
                    </Action>
                </section>
            </div>
        </FormPage>
    );
}

Edit.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

/** Where the job reports to, with lines that can be pasted as they are. */
function PushUrl({ url }: { url: string }) {
    const examples = [
        { name: 'failures', code: `0 3 * * * /path/to/job.sh; curl -fsS -m 10 --retry 3 -o /dev/null ${url}/$?` },
        {
            name: 'output',
            code: [
                '/path/to/job.sh > /tmp/job.log 2>&1',
                `tail -c 10000 /tmp/job.log | curl -fsS -m 10 --retry 3 -o /dev/null --data-binary @- ${url}/$?`,
            ].join('; '),
        },
        {
            name: 'start',
            code: [
                `curl -fsS -m 10 --retry 3 -o /dev/null ${url}/start`,
                '/path/to/job.sh',
                `curl -fsS -m 10 --retry 3 -o /dev/null ${url}/$?`,
            ].join('\n'),
        },
    ] as const;

    return (
        <Section title={t('monitors.push.title')} description={t('monitors.push.description')}>
            <CopyField value={url} />
            {examples.map(({ name, code }) => (
                <div key={name} className="grid gap-2">
                    <div className="grid gap-1">
                        <h3 className="text-sm font-medium">{t(`monitors.push.${name}`)}</h3>
                        <p className="text-sm text-muted-foreground">{t(`monitors.push.${name}Hint`)}</p>
                    </div>
                    <CopyField value={code} label={t('monitors.push.copy')} multiline />
                </div>
            ))}
        </Section>
    );
}

function Action({ title, description, children }: { title: string; description: string; children: ReactNode }) {
    return (
        <div className="flex flex-wrap items-center justify-between gap-4 p-5">
            <div className="grid gap-1">
                <h2 className="text-sm font-semibold">{title}</h2>
                <p className="text-sm text-muted-foreground">{description}</p>
            </div>
            {children}
        </div>
    );
}
