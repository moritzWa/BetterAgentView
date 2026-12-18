// Generated. Edit the .mts source, not this file.
import { z } from 'zod';
import { ReadContext, Status, Health, Reason, DashboardCategory, VisibilityAction, outboundPageKey, routes, ScheduleRequest, ReminderSnapshot } from './contract.mjs';
const id = z.string().min(1).max(200), counter = z.number().int().nonnegative().max(Number.MAX_SAFE_INTEGER);
// Consumers tolerate additive response fields, but known fields never change type.
const object = (shape) => z.object(shape);
export const OkResponse = object({ ok: z.literal(true) }).meta({ id: 'OkResponse' });
export const PairStartResponse = object({ device_code: z.string().min(1), verification_uri: z.string().url(), expires_in: counter, interval: counter }).meta({ id: 'PairStartResponse' });
export const PairTokenResponse = object({ access_token: z.string().min(1), token_type: z.literal('Bearer'), expires_at: counter, owner_id: z.string(), device_id: id, database_epoch: id }).meta({ id: 'PairTokenResponse' });
export const BatchResponse = object({ batch_id: id, session_id: id, committed: z.boolean(), through: counter.nullable(), next_chunk: counter.nullable() }).meta({ id: 'BatchResponse' });
export const CursorsResponse = object({ mismatch: z.array(id) }).meta({ id: 'CursorsResponse' });
export const VerifyResponse = object({ session_id: id, match: z.boolean(), reason: z.enum(['missing', 'match', 'differs']), cloud_cursor: counter.optional(), cloud_count: counter.optional() }).meta({ id: 'VerifyResponse' });
export const RuntimeAlert = object({ incident: counter, stale_for_ms: counter }).meta({ id: 'RuntimeAlert' });
export const PollResponse = object({ pending: z.boolean(), generation: counter, active_until: counter, runtime_alert: RuntimeAlert.nullable().optional(), probe: object({ probe_id: id, session_id: id }).nullable().optional() }).meta({ id: 'PollResponse' });
export const MessageLease = object({ operation_id: id, session_id: id, message_id: id, text: z.string().min(1).max(50_000), base_cursor: counter, expires_at: counter, context: ReadContext.nullable().optional() }).meta({ id: 'MessageLease' });
export const ConfirmationLease = object({ needs_confirmation: id }).meta({ id: 'ConfirmationLease' });
export const VisibilityLease = object({ operation_id: id, session_id: id, message_id: id, action: VisibilityAction, schedule: ScheduleRequest.optional(), expires_at: counter }).meta({ id: 'VisibilityLease' });
export const LeaseResponse = object({ message: z.union([MessageLease, ConfirmationLease]).nullable(), visibility: VisibilityLease.optional() }).meta({ id: 'LeaseResponse' });
export const StartLease = object({ operation_id: id, directory: z.string(), text: z.string(), expires_at: counter }).meta({ id: 'StartLease' });
export const StartLeaseResponse = object({ start: StartLease.nullable() }).meta({ id: 'StartLeaseResponse' });
export const DeliveryStatus = z.enum(['queued', 'leased', 'accepted', 'needs_confirmation', 'failed', 'expired', 'uncertain', 'cancelled']).meta({ id: 'DeliveryStatus' });
export const StartStatus = z.enum(['queued', 'leased', 'started', 'created_not_started', 'failed', 'expired', 'uncertain', 'cancelled']).meta({ id: 'StartStatus' });
export const ReceiptResponse = object({ operation_id: id, session_id: id, status: DeliveryStatus, message_id: id, expires_at: counter, delivery_confirmed: z.boolean(), next_action: z.string().nullable() }).meta({ id: 'ReceiptResponse' });
export const StartReceiptResponse = object({ operation_id: id, status: StartStatus, directory: z.string(), session_id: id.nullable(), started: z.boolean(), prompt_accepted: z.boolean(), reason: z.string().nullable(), expires_at: counter, next_action: z.string().nullable() }).meta({ id: 'StartReceiptResponse' });
export const ArtifactResponse = object({ artifact_id: id, sha256: z.string().regex(/^[a-f0-9]{64}$/), bytes: counter }).meta({ id: 'ArtifactResponse' });
const artifactMetadata = object({ artifact_id: id, session_id: id, title: z.string(), name: z.string(), mime_type: z.string(), byte_length: counter, sha256: z.string() }).passthrough();
export const nativeSchemas = { OkResponse, PairStartResponse, PairTokenResponse, BatchResponse, CursorsResponse, VerifyResponse, PollResponse, LeaseResponse, MessageLease, VisibilityLease, StartLeaseResponse, ReceiptResponse, StartReceiptResponse, ArtifactResponse };
export const responseByRoute = {
    [routes.checked]: OkResponse, [routes.reminderPage]: OkResponse, [routes.runtime]: OkResponse, [routes.probe]: OkResponse, [routes.poll]: PollResponse, [routes.lease]: LeaseResponse, [routes.startLease]: StartLeaseResponse,
    [routes.ack]: ReceiptResponse, [routes.startAck]: StartReceiptResponse, [routes.cursors]: CursorsResponse, [routes.verify]: VerifyResponse,
    [routes.batches]: BatchResponse, [routes.artifact]: ArtifactResponse, [routes.pairStart]: PairStartResponse, [routes.pairToken]: PairTokenResponse,
};
// Extensions preserve existing rich read results. Each tool has a distinct typed
// envelope; schemas validate critical nested fields and do not discard metadata.
const extensible = (shape) => z.object(shape).passthrough();
const freshness = { source_checked_at: counter.nullable().optional(), mac_seen_recently: z.boolean().optional(), history_fresh: z.boolean().optional() };
const row = extensible({ session_id: id, title: z.string(), status: Status, health: Health.optional() });
const message = extensible({ message_id: id, role: z.enum(['user', 'assistant']), message_order: counter, text: z.string(), truncated: z.boolean().optional(), offset: counter.optional() });
const delivery = ReceiptResponse.extend({ delivery_state: z.string(), claim_ceiling: z.string(), say_to_owner: z.string(), report_rule: z.string(), ...freshness }).passthrough();
const queueFields = { created_at: counter, revision: z.string().regex(/^[a-f0-9]{64}$/), text_preview: z.string(), preview_truncated: z.boolean(), can_edit: z.boolean(), can_cancel: z.boolean() };
const queueEntry = ReceiptResponse.extend(queueFields);
export const queueChangeOutcome = z.enum(['edited', 'unchanged', 'cancelled', 'already_cancelled', 'already_accepted', 'delivery_started', 'delivery_unknown', 'expired', 'failed', 'held', 'revision_conflict', 'not_found']);
const queueChange = delivery.extend({ ...queueFields, outcome: queueChangeOutcome.exclude(['not_found']) }).or(object({ outcome: z.literal('not_found'), say_to_owner: z.string(), report_rule: z.string() }));
const start = StartReceiptResponse.extend({ delivery_state: z.string(), claim_ceiling: z.string(), say_to_owner: z.string(), report_rule: z.string(), ...freshness }).passthrough();
const enqueue = object({ enqueued: z.literal(true), operation_id: id, say_to_owner: z.string().min(1), voice_handoff: z.string().optional(), report_rule: z.string().optional() });
const visibility = object({ operation_id: id, session_id: id, action: VisibilityAction, status: z.enum(['queued', 'applied', 'failed', 'expired', 'uncertain']), say_to_owner: z.string() });
const scheduleReceipt = visibility.extend({ reminder_id: id.optional() });
const categoryCounts = z.record(z.string(), counter);
const messageTruncation = object({ truncated: z.literal(true), message_id: id, offset: counter });
const reviewActions = object({ schedule: object({ operation_id: id, due_at: z.string(), status: z.enum(['queued', 'leased', 'applied']) }).optional(), reply: object({ operation_id: id, status: DeliveryStatus }).optional(), visibility: object({ operation_id: id, action: VisibilityAction, status: z.enum(['queued', 'leased', 'applied', 'uncertain']) }).optional() });
const blocker = z.enum(['question', 'approval', 'failed']).optional();
const voiceSession = z.object({ review_reason: z.enum(['decision', 'completed_work', 'unconfirmed_reply']).optional(), blocker, review_key: z.string().optional(), id, title: z.string(), status: DashboardCategory, user: z.string().nullable(), agent: z.string().nullable(), user_truncation: messageTruncation.optional(), agent_truncation: messageTruncation.optional(), review: z.literal(true).optional(), review_actions: reviewActions.optional() }).strict();
const directoryGroup = z.object({ path: z.string(), label: z.string(), counts: categoryCounts, sessions: z.array(voiceSession), working: z.array(voiceSession) }).strict();
const usableSnapshot = z.enum(['fresh', 'stale', 'partial']);
const snapshotState = usableSnapshot.or(z.literal('unavailable'));
const reviewCandidate = object({ review_reason: z.enum(['decision', 'completed_work', 'unconfirmed_reply']).optional(), blocker, review_key: z.string(), user: z.string().nullable(), agent: z.string().nullable(), id, title: z.string(), status: DashboardCategory, directory: z.string(), review_actions: reviewActions.optional() });
const reviewCoverage = object({ reviewed: counter, remaining: counter, held: object({ reply: counter, visibility: counter }), deferred: object({ not_ready: counter.optional(), workers: counter, monitors: counter, routine_working: counter, unsupported: counter }) });
const reviewSnapshot = { snapshot_state: usableSnapshot, snapshot_age_ms: counter, snapshot_partial: z.boolean() };
const reviewScope = { ...reviewSnapshot, directory: z.string().nullable(), directory_match: z.boolean().nullable(), coverage: reviewCoverage };
export const toolOutputs = {
    list_visible_sessions: object({ snapshot_state: snapshotState, snapshot_age_ms: counter.nullable(), directory_match: z.boolean().nullable(), counts: categoryCounts.nullable(), directories: z.array(directoryGroup), warning: z.string().optional() }),
    next_visible_session: z.discriminatedUnion('state', [
        object({ ...reviewScope, state: z.literal('ready'), candidate: reviewCandidate }),
        object({ ...reviewScope, state: z.literal('exhausted'), candidate: z.null() }),
        object({ ...reviewSnapshot, snapshot_state: z.literal('fresh'), state: z.literal('directory_absent'), candidate: z.null() }),
        object({ snapshot_state: z.literal('unavailable'), snapshot_age_ms: z.null(), state: z.literal('unavailable'), candidate: z.null() }),
    ]),
    snapshot_diagnostics: z.object({ state: z.enum(['fresh', 'stale', 'unavailable']), reasons: z.array(z.string()), checked_at: counter, runtime_stored_at: counter.nullable(), last_mac_seen_at: counter.nullable(), snapshot_captured_at: counter.nullable(), snapshot_stored_at: counter.nullable(), session_count: counter.nullable() }).strict(),
    list_artifacts: extensible({ artifacts: z.array(artifactMetadata) }),
    mac_presence: extensible({ bridge: z.enum(['online', 'offline', 'unknown']), internet: z.enum(['reachable', 'unknown']), history_sync: z.enum(['fresh', 'stale', 'partial', 'unknown']), last_heartbeat_at: counter.nullable(), last_successful_sync_at: counter.nullable() }),
    new_since_last_check: extensible({ available: z.boolean(), changes: z.array(extensible({ session_id: id, change: z.enum(['needs_you', 'finished']), reason: Reason.nullable() })), note: z.string() }),
    list_sessions: z.union([extensible({ sessions: z.array(row).length(0), counts: z.null(), partial: z.literal(true), status_fresh: z.literal(false), note: z.string() }), extensible({ sessions: z.array(row), counts: extensible({ total: counter, working: counter, needs_you: counter, done: counter, scheduled: counter, unknown: counter }), status_fresh: z.boolean(), status_observed_at: counter.nullable(), next_after: z.string().nullable(), ...freshness })]),
    session_replies: extensible({ replies: z.array(extensible({ event_id: z.string(), session_id: id, message_id: id, message_order: counter, chars: counter, at: counter })), cursor: z.string(), more: z.boolean(), watching: z.array(id), note: z.string() }),
    session_health: z.union([extensible({ found: z.literal(false), health: z.literal('unknown'), health_live: z.literal(false), note: z.string() }), extensible({ found: z.literal(true), session_id: id, status: Status, health: Health, health_live: z.boolean() })]),
    session_brief: z.union([extensible({ found: z.literal(false), note: z.string() }), extensible({ found: z.literal(true), history_state: z.enum(['available', 'unavailable']), session: row.extend({ id: id.optional(), dashboard_status: DashboardCategory.optional() }), transcript: z.array(message), review_actions: reviewActions.optional(), data_age: extensible({ snapshot_state: snapshotState, snapshot_age_ms: counter.nullable(), snapshot_partial: z.boolean().optional(), status_fresh: z.boolean(), context_fresh: z.boolean(), caveat: z.string().nullable() }), send_params: object({ session_id: id, base_cursor: counter, context: ReadContext }).nullable() })]),
    search_history: extensible({ matches: z.array(extensible({ session_id: id, message_id: id, role: z.enum(['user', 'assistant']), excerpt: z.string(), excerpt_offset: counter })), ...freshness }),
    read_session: extensible({ messages: z.array(message), cursor: counter, context: ReadContext, page_kind: z.enum(['older', 'newer', 'latest']), next_after: counter.nullable(), next_before: counter.nullable(), ...freshness }),
    read_message: extensible({ message_id: id, role: z.enum(['user', 'assistant']), text: z.string(), offset: counter, next_offset: counter.nullable(), ...freshness }),
    send_session_message: enqueue.extend({ write_action: z.literal('send_session_message'), session_id: id, message_id: id }),
    list_outbound_messages: object({ as_of: counter, messages: z.array(queueEntry), next_before_sequence: outboundPageKey.nullable() }),
    message_status: delivery.extend({ ...queueFields, text: z.string().optional() }), cancel_message: queueChange, edit_queued_message: queueChange,
    hide_session: visibility, unhide_session: visibility, session_visibility_status: visibility,
    snooze_session: scheduleReceipt, set_session_reminder: scheduleReceipt, cancel_session_reminder: scheduleReceipt, unsnooze_session: scheduleReceipt, schedule_operation_status: scheduleReceipt,
    list_session_reminders: object({ snapshot: ReminderSnapshot.nullable(), snapshot_state: z.enum(['fresh', 'stale', 'unavailable']), next_cursor: z.string().nullable() }),
    list_frequent_directories: object({ directories: z.array(object({ path: z.string(), display_name: z.string(), aliases: z.array(z.string()), session_count: counter, last_used_at: counter })), has_more: z.boolean(), partial: z.boolean(), note: z.string() }),
    start_session: enqueue.extend({ write_action: z.literal('start_session') }), start_status: start, cancel_start: start,
};
