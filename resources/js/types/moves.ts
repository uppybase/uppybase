export type MoveStatus = 'waiting' | 'connected' | 'handed_over' | 'completed' | 'cancelled' | 'expired';

/** One attempt to move the installation, as the server that is being left sees it. */
export interface ServerMove {
    id: string;
    status: MoveStatus;
    started_by: string | null;
    expires_at: string;
    /** Where the other server called from. */
    peer_address: string | null;
    new_address: string | null;
    connected_at: string | null;
    handed_over_at: string | null;
    ended_at: string | null;
    created_at: string;
}

export type TakeoverStep = 'connecting' | 'stopping' | 'copying' | 'restoring' | 'activating' | 'done';

/** Where a copy or takeover stands on the server a move goes to. */
export interface TakeoverProgress {
    kind: 'copy' | 'takeover';
    step: TakeoverStep;
    received_bytes: number;
    expected_bytes: number | null;
    started_at: string;
    updated_at: string;
    error: string | null;
}
