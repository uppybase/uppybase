import type { DayOfWeek } from '@/types/maintenance';

export type BackupDestination = 'local' | 's3';
export type BackupStatus = 'pending' | 'running' | 'completed' | 'failed';
export type BackupFrequency = 'off' | 'daily' | 'weekly';

export interface Backup {
    id: string;
    destination: BackupDestination;
    status: BackupStatus;
    path: string;
    size_bytes: number | null;
    error: string | null;
    started_at: string | null;
    finished_at: string | null;
    created_at: string;
}

export interface BackupSettings {
    frequency: BackupFrequency;
    run_at: string;
    weekday: DayOfWeek;
    timezone: string;
    keep: number;
    local_enabled: boolean;
    s3_enabled: boolean;
    s3_bucket: string | null;
    s3_region: string | null;
    s3_endpoint: string | null;
    s3_access_key_id: string | null;
    s3_path_style: boolean;
    /** Whether a secret access key is stored; the key itself never reaches the browser. */
    s3_has_secret: boolean;
}
