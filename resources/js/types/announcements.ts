import type { AnnouncementLevel } from '@/types';

/** One announcement on several status pages, in the list of them. */
export interface SharedAnnouncementSummary {
    id: string;
    title: string;
    level: AnnouncementLevel;
    created_at: string;
    tally: { pages: number; open: number; own_text: number };
}

export interface SharedAnnouncement {
    id: string;
    title: string;
    body: string | null;
    level: AnnouncementLevel;
    resolved_at: string | null;
    created_at: string;
    /** How many pages it was posted on; some may have deleted theirs since. */
    pages: number;
}

/** How it stands on one page. */
export interface AnnouncementCopy {
    id: string;
    page: { id: string; name: string; slug: string; published: boolean };
    resolved_at: string | null;
    updated_at: string;
    /** What the page says instead, when it was changed there. */
    own: { title: string; body: string | null; level: AnnouncementLevel } | null;
    /** How many people an email about this page reaches. */
    readers: number;
}

export interface PageOption {
    id: string;
    name: string;
    slug: string;
    custom_domain: string | null;
    published: boolean;
}

/** Where an announcement would go now, and who would hear of it. */
export interface AnnouncementPreview {
    pages: { id: string; name: string }[];
    unpublished: { id: string; name: string }[];
    emails: number;
    people: number;
}
