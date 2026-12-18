// Generated. Edit the .mts source, not this file.
// The only hand-written bridge wire contract. Generate Rust/JSON Schema with
// npm run contracts:generate. Never add a second validator or wire DTO elsewhere.
import { z } from 'zod';
export const limits = { cursorBatch: 1000, cursorMax: 4000, batchChunk: 400, batchMessages: 500, snapshotStatuses: 1000, artifactBytes: 512_000 };
export const routes = { reminderPage: '/v1/connector/reminders', runtime: '/v1/connector/runtime', checked: '/v1/connector/checked', poll: '/v1/connector/poll', probe: '/v1/connector/probe', lease: '/v1/connector/lease', ack: '/v1/connector/ack', startLease: '/v1/connector/start-lease', startAck: '/v1/connector/start-ack', cursors: '/v1/sync/cursors', verify: '/v1/sync/verify', batches: '/v1/sync/batches', artifact: '/v1/artifacts', pairStart: '/pair/start', pairToken: '/pair/token' };
const id = z.string().min(1).max(200);
const counter = z.number().int().min(0).max(Number.MAX_SAFE_INTEGER);
const operation = z.string().regex(/^[A-Za-z0-9_-]{8,160}$/);
export const Status = z.enum(['working', 'needs_you', 'done', 'scheduled', 'unknown']).meta({ id: 'Status' });
export const statusRank = { needs_you: 0, working: 1, unknown: 2, scheduled: 3, done: 4 };
export const Completion = z.enum(['unconfirmed', 'task_done', 'project_done']).default('unconfirmed').meta({ id: 'Completion' });
export const Reason = z.enum(['question', 'approval', 'failed', 'reply']).meta({ id: 'Reason' });
export const Health = z.enum(['running', 'idle', 'potentially_stalled', 'failed', 'unknown']).default('unknown').meta({ id: 'Health' });
export const ProgressKind = z.enum(['tool', 'shell', 'text']).meta({ id: 'ProgressKind' });
export const InFlight = z.enum(['tool', 'shell']).meta({ id: 'InFlight' });
export const RuntimeStatus = z.object({
    session_id: id, status: Status, completion: Completion, reason: Reason.nullable(),
    updated_at: counter, can_message: z.boolean(), last_user_message_id: id.nullable().default(null),
    last_user_ms: counter.default(0), top_level: z.boolean().default(true), attention_assessed: z.boolean().default(false),
    directory: z.string().min(1).max(4096).nullable().default(null), health: Health,
    turn_started_at: counter.nullable().optional(), last_progress_at: counter.nullable().optional(),
    last_progress_kind: ProgressKind.nullable().optional(), in_flight: InFlight.nullable().optional(),
}).strict().meta({ id: 'RuntimeStatus' });
export const DashboardCategory = z.enum(['needs_input', 'working', 'task_done', 'project_done', 'idle', 'ready_for_review', 'scheduled', 'paused', 'unknown']).meta({ id: 'DashboardCategory' });
export const DashboardSession = z.object({ id, session_id: id, title: z.string().max(1000), provider: z.string().max(100), directory: z.string().max(4096), directory_id: z.string().max(4100), directory_path: z.string().max(4096), directory_label: z.string().max(4096), category: DashboardCategory, group_key: z.string().max(4096), listed: z.boolean() }).strict().meta({ id: 'DashboardSession' });
export const DashboardGroup = z.object({ key: z.string().max(4096), label: z.string().max(4096), total: counter, listed: counter }).strict().meta({ id: 'DashboardGroup' });
export const DashboardSnapshot = z.object({ dashboard_id: id, captured_at: counter, terminal_title: z.string().max(4096), filter: z.string().max(4096), view: z.enum(['status', 'directory']), partial: z.boolean(), sessions: z.array(DashboardSession).max(1000), groups: z.array(DashboardGroup).max(1000) }).strict().meta({ id: 'DashboardSnapshot' });
export const SnapshotTrace = z.object({ read_at: counter, read_source: z.enum(['desktop', 'connector']), desktop_generated_at: counter.optional(), desktop_session_count: counter.optional(), desktop_publish_result: z.enum(['ok', 'no_state_directory', 'mkdir_failed', 'serialize_failed', 'oversized', 'write_failed', 'rename_failed']).optional(), read_result: z.enum(['accepted', 'missing', 'expired', 'invalid', 'oversized', 'clock_ahead', 'read_error', 'refresh_failed']), previous_upload_at: counter.optional(), previous_upload_result: z.enum(['ok', 'failed', 'legacy_retry']).optional() }).strict().meta({ id: 'SnapshotTrace' });
export const OwnerScope = z.enum(['paired_owner']).meta({ id: 'OwnerScope' });
export const OwnerSession = DashboardSession.omit({ group_key: true, listed: true }).meta({ id: 'OwnerSession' });
export const OwnerView = z.object({ scope: OwnerScope, version: z.literal(1), capture_id: id, captured_at: counter, partial: z.boolean(), sessions: z.array(OwnerSession).max(1000) }).strict().meta({ id: 'OwnerView' });
export const ProjectDirectory = z.object({ path: z.string().min(1).max(4096), aliases: z.array(z.string().max(4096)).max(6), session_count: counter, last_used_at: counter }).strict().meta({ id: 'ProjectDirectory' });
export const ProjectCatalog = z.object({ directories: z.array(ProjectDirectory).max(1000), partial: z.boolean() }).strict().meta({ id: 'ProjectCatalog' });
export const SessionReminder = z.object({ reminder_id: id, session_id: id, due_at: z.string().max(100), text: z.string().max(10000), status: z.string().max(30), deferred: z.boolean(), deferred_at_ms: counter.nullable().optional(), text_truncated: z.boolean().optional() }).strict().meta({ id: 'SessionReminder' });
export const ReminderSnapshot = z.object({ captured_at: counter, available: z.boolean(), partial: z.boolean(), reminders: z.array(SessionReminder).max(1000), error: z.string().optional() }).strict().meta({ id: 'ReminderSnapshot' });
export const ReminderPage = z.object({ capture_id: id, captured_at: counter, page: counter.max(100000), complete: z.boolean(), reminders: z.array(SessionReminder).max(100) }).strict().meta({ id: 'ReminderPage' });
export const ScheduleRequest = z.object({ kind: z.enum(['snooze', 'reminder', 'cancel', 'keep']), due_at: z.string().optional(), duration_seconds: z.number().int().positive().max(31536000).optional(), text: z.string().min(1).max(10000).optional(), reminder_id: z.string().regex(/^wl_[A-Za-z0-9_]+$/).optional() }).strict().meta({ id: 'ScheduleRequest' });
export const RuntimeSnapshot = z.object({ available: z.boolean(), partial: z.boolean(), truncated: z.boolean().default(false), statuses: z.array(RuntimeStatus).max(limits.snapshotStatuses), dashboard: DashboardSnapshot.optional(), snapshot_trace: SnapshotTrace.optional(), owner_view: OwnerView.optional(), project_catalog: ProjectCatalog.optional(), reminders: ReminderSnapshot.optional() }).strict().meta({ id: 'RuntimeSnapshot' });
export const ObservedRuntimeSnapshot = RuntimeSnapshot.extend({ checked_at: counter.nullable().default(null) }).strip().meta({ id: 'ObservedRuntimeSnapshot' });
export const Role = z.enum(['user', 'assistant']).meta({ id: 'Role' });
export const BatchKind = z.enum(['baseline', 'delta', 'replace']).meta({ id: 'BatchKind' });
export const AckStatus = z.enum(['accepted', 'needs_confirmation', 'failed']).meta({ id: 'AckStatus' });
export const StartAckStatus = z.enum(['started', 'created_not_started', 'failed', 'uncertain']).meta({ id: 'StartAckStatus' });
export const Message = z.object({ id, role: Role, order: counter, created_at: counter, updated_at: counter, text: z.string().max(1_000_000) }).strict().meta({ id: 'Message' });
export const Session = z.object({ title: z.string().max(1000), archived: z.boolean(), visible_before: counter.nullable(), deleted: z.boolean() }).strict().meta({ id: 'Session' });
export const BatchShape = z.object({ version: z.literal(1), batch_id: id, session_id: id, kind: BatchKind, from: counter, through: counter,
    upload_id: id.optional(), chunk: counter.optional(), complete: z.boolean().optional(), session: Session, messages: z.array(Message).max(limits.batchMessages), delete_ids: z.array(id).max(limits.batchMessages),
}).strict().meta({ id: 'Batch' });
export const Batch = BatchShape.superRefine((b, ctx) => {
    const fail = () => ctx.addIssue({ code: 'custom', message: 'invalid_batch' });
    if (b.kind === 'baseline' || b.kind === 'replace') {
        if (!b.upload_id || b.chunk === undefined || b.complete === undefined || b.from !== 0 || b.delete_ids.length)
            fail();
    }
    else {
        if (b.through <= b.from)
            fail();
        if ([b.upload_id, b.chunk, b.complete].some(v => v !== undefined) && (!b.upload_id || b.chunk === undefined || b.complete === undefined))
            fail();
    }
    const ids = b.messages.map(m => m.id);
    if (new Set(ids).size !== ids.length || new Set(b.delete_ids).size !== b.delete_ids.length || ids.some(i => b.delete_ids.includes(i)))
        fail();
    if (b.session.deleted && (b.messages.length || b.delete_ids.length))
        fail();
});
export const ReadContext = z.object({ version: z.literal(1), anchor_order: z.number().int().min(-1), anchor_bytes: counter.max(1_000_000), prefix_hash: z.string().regex(/^[a-f0-9]{64}$/), visible_before: counter.nullable() }).strict().meta({ id: 'ReadContext' });
export const CursorPointer = z.object({ session_id: id, cursor: counter }).strict().meta({ id: 'CursorPointer' });
export const CursorRequest = z.object({ sessions: z.array(CursorPointer).max(limits.cursorMax) }).strict().meta({ id: 'CursorRequest' });
export const CheckedRequest = z.object({ complete: z.boolean().optional(), skipped: counter.optional(), behind: counter.max(100_000).optional(), behind_since: counter.nullable().optional() }).strict().meta({ id: 'CheckedRequest' });
export const ProbeResult = z.object({ probe_id: id, status: RuntimeStatus.nullable() }).strict().meta({ id: 'ProbeResult' });
export const EmptyRequest = z.object({}).strict().meta({ id: 'EmptyRequest' });
export const AckRequest = z.object({ operation_id: id, message_id: id, status: AckStatus }).strict().meta({ id: 'AckRequest' });
export const StartAckRequest = z.object({ operation_id: id, status: StartAckStatus, session_id: id.nullable(), reason: z.string().regex(/^[a-z_]{1,40}$/).nullable() }).strict().meta({ id: 'StartAckRequest' });
export const VerifyRequest = z.object({ session_id: id, hash: z.string().regex(/^[a-f0-9]{32}$/), cursor: counter.optional(), count: counter.optional() }).strict().meta({ id: 'VerifyRequest' });
export const PairStart = z.object({ device_id: z.string().regex(/^[A-Za-z0-9_-]{8,100}$/), database_epoch: z.string().regex(/^[A-Za-z0-9_-]{8,100}$/), label: z.string().max(100) }).strict().meta({ id: 'PairStart' });
export const PairToken = z.object({ device_code: z.string() }).strict().meta({ id: 'PairToken' });
export const MimeType = z.enum(['text/html', 'text/plain', 'image/png', 'image/jpeg', 'application/pdf', 'application/zip']).meta({ id: 'MimeType' });
export const ArtifactUpload = z.object({ artifact_id: z.string().regex(/^[a-f0-9]{32}$/), session_id: id, title: z.string().trim().min(1).max(160),
    name: z.string().min(1).max(160).regex(/^[^/\\\x00-\x1f\x7f]+$/).refine(n => n !== '.' && n !== '..'), mime_type: MimeType,
    blob: z.string().min(4).max(Math.ceil(limits.artifactBytes / 3) * 4).regex(/^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/), confirmed: z.literal(true),
}).strict().meta({ id: 'ArtifactUpload' });
// MCP advertises these same schemas and parses them before a typed handler runs.
// Keep input defaults here, not in a second registration-site schema.
export const VisibilityAction = z.enum(['hide', 'unhide', 'schedule']).meta({ id: 'VisibilityAction' });
// Keep the client schema identical to other MCP IDs. Outbox.setVisibility
// rejects control characters before persisting a request.
const visibilityInput = z.object({ operation_id: operation, session_id: id });
const queuedMessageRef = { message_id: id.optional(), operation_id: id.optional() };
const messageRevision = z.string().regex(/^[a-f0-9]{64}$/).describe('Exact revision from list_outbound_messages or message_status.');
export const outboundPageKey = z.string().regex(/^[1-9][0-9]{0,18}$/);
const reviewedKeys = z.array(z.string().min(1).max(4096)).max(1000).default([]).describe('Cumulative review_key values of turns already presented or skipped. A new reply gets a new key.');
export const toolInputs = {
    list_visible_sessions: z.object({ reviewed_keys: reviewedKeys, inventory: z.boolean().default(false).describe('Use only for explicit full visible inventory or dashboard counts.'), directory: z.string().min(1).max(4100).optional(), include_scheduled_and_paused: z.boolean().default(false) }),
    next_visible_session: z.object({ include_other_sessions: z.boolean().default(false).describe('Only when explicitly requested: include working, idle, scheduled, paused, workers and monitors. Never enable automatically on exhaustion.'), reviewed_keys: reviewedKeys, directory: z.string().min(1).max(4100).optional().describe("Exact directory path from list_visible_sessions. Omit for whole-dashboard review."), reviewed_ids: z.array(id).max(1000).default([]).describe("Cumulative exact candidate.id values explicitly skipped as whole sessions, including future replies. Preserve all earlier IDs; for ordinary turn review use reviewed_keys instead.") }),
    list_artifacts: z.object({ session_id: id }),
    preview_artifact: z.object({ artifact_id: id }),
    mac_presence: z.object({}), snapshot_diagnostics: z.object({}), new_since_last_check: z.object({}),
    list_sessions: z.object({ status: z.enum(['all', 'active', ...Status.options]).default('all'), view: z.enum(['recent', 'all']).default('recent'), query: z.string().max(100).default(''), after: z.string().max(200).default(''), limit: z.number().int().min(1).max(50).default(14), detail: z.boolean().default(false) }),
    session_health: z.object({ session_id: id }),
    session_replies: z.object({ cursor: z.string().regex(/^c[0-9]{1,15}$/).optional().describe('Opaque cursor returned by an earlier session_replies call. Omit it to start tracking from now.'), session_ids: z.array(id).min(1).max(20).optional().describe('Only these sessions. Naming a session also starts recording its finished replies.'), limit: z.number().int().min(1).max(50).default(20) }),
    session_brief: z.object({ session_id: id.optional(), query: z.string().min(1).max(100).optional() }),
    search_history: z.object({ query: z.string().min(1).max(200), limit: z.number().int().min(1).max(30).default(8), excerpt_chars: z.number().int().min(100).max(2000).default(400), offset: z.number().int().min(0).max(500).default(0) }),
    read_session: z.object({ session_id: id, after: z.number().int().min(-1).optional(), before: counter.optional(), limit: z.number().int().min(1).max(20).default(10) }),
    read_message: z.object({ session_id: id, message_id: id, offset: z.number().int().min(0).max(1_000_000).default(0) }),
    send_session_message: z.object({ operation_id: operation, session_id: id, text: z.string().min(1).max(50_000), base_cursor: counter.optional(), context: ReadContext.optional() }),
    list_outbound_messages: z.object({ session_id: id.optional(), include_history: z.boolean().default(false), before_sequence: outboundPageKey.optional(), limit: z.number().int().min(1).max(30).default(10) }),
    message_status: z.object({ ...queuedMessageRef, include_text: z.boolean().default(false) }),
    cancel_message: z.object({ ...queuedMessageRef, expected_revision: messageRevision.optional(), confirmed: z.literal(true) }),
    edit_queued_message: z.object({ ...queuedMessageRef, expected_revision: messageRevision, text: z.string().min(1).max(50_000), confirmed: z.literal(true) }),
    hide_session: visibilityInput, unhide_session: visibilityInput.extend({ confirmed: z.literal(true) }), session_visibility_status: z.object({ operation_id: operation }),
    snooze_session: visibilityInput.extend({ due_at: z.string().optional().describe('RFC3339 timestamp with explicit UTC Z or numeric offset. Never send a timezone-less wall time.'), duration_seconds: z.number().int().positive().max(31536000).optional(), text: z.string().min(1).max(10000), reminder_id: z.string().regex(/^wl_[A-Za-z0-9_]+$/).optional() }),
    set_session_reminder: visibilityInput.extend({ due_at: z.string().optional(), duration_seconds: z.number().int().positive().max(31536000).optional(), text: z.string().min(1).max(10000), reminder_id: z.string().regex(/^wl_[A-Za-z0-9_]+$/).optional() }),
    cancel_session_reminder: visibilityInput.extend({ reminder_id: z.string().regex(/^wl_[A-Za-z0-9_]+$/) }),
    unsnooze_session: visibilityInput,
    list_session_reminders: z.object({ session_id: id.optional(), include_history: z.boolean().default(false), cursor: z.string().max(1000).optional(), limit: z.number().int().min(1).max(30).default(20) }),
    schedule_operation_status: z.object({ operation_id: operation }),
    list_frequent_directories: z.object({ query: z.string().max(100).default(''), limit: z.number().int().min(1).max(50).default(12) }),
    start_session: z.object({ operation_id: operation.describe('Fresh unique ID for each distinct new session request, even in the same project/date. Preserve this ID and exact arguments on transport retries. On conflict inspect existing_start or start_status; do not automatically create a replacement.'), directory: z.string().min(2).max(1024).describe('Absolute path, ~/ path, home-relative path (code/understand), or whole known project name. Case-insensitive known matches resolve canonically; ambiguous matches are refused. Look up list_frequent_directories(query) before asking the owner for a path. Preserve the exact spelling on retries.'), text: z.string().min(1).max(50_000) }),
    start_status: z.object({ operation_id: id }), cancel_start: z.object({ operation_id: id, confirmed: z.literal(true) }),
};
export const wireSchemas = { ReminderPage, RuntimeSnapshot, Message, Session, Batch: BatchShape, ReadContext, CursorPointer, CursorRequest, CheckedRequest, EmptyRequest, ProbeResult, AckRequest, StartAckRequest, VerifyRequest, PairStart, PairToken, ArtifactUpload };
