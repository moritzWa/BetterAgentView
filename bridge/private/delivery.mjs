// Pure helpers: what the model may honestly say about one send. No I/O.
// claim_ceiling is the strongest claim allowed: none < queued < accepted < completed.

export const REPORT_RULE='Report status only when asked or when the owner needs to act. Never claim more than claim_ceiling. Queued means saved for automatic pickup. Accepted means OpenCode accepted it for processing, not that it appeared as a user turn or finished. Only report a completed turn after confirmed completion.';
export const QUEUE_CHANGE_RULE='Use say_to_owner. Only cancelled or already_cancelled means it was retracted. OpenCode acceptance is not completion and cannot be undone here. Do not automatically send a follow-up or retry with a newer revision.';

const SAYS={
  not_sent:'Not sent. Nothing reached the session.',
  queued_mac_offline:'Message saved for automatic pickup when your Mac reconnects.',
  queued_waiting_for_mac:'Message saved for automatic pickup.',
  delivery_in_progress:'The Mac picked up the message. OpenCode has not confirmed acceptance.',
  accepted_by_session:'OpenCode queued your message for processing.',
  accepted_into_running_turn:'OpenCode accepted your message into the running turn. The agent reads it at its next step; anything it already started is not stopped.',
  completed_confirmed:'The session got it, finished, and replied.',
  needs_confirmation:'It is held. The session changed after you decided. I need your OK before it goes.',
  needs_confirmation_blocked:'It is waiting behind an earlier message that needs your OK.',
  rejected_stale_context:'Not sent. The session changed after I read it. I will re-read it and ask you once.',
  cancelled:'That message was cancelled. The session never got it.',
  failed:'The Mac reported it could not hand the message to OpenCode.',
  expired:'The request expired and is no longer queued.',
  uncertain:'I cannot confirm whether OpenCode accepted the message.',
};

const view=(delivery_state,claim_ceiling,owner_action='none',say=delivery_state)=>({
  delivery_state,say_to_owner:SAYS[say],claim_ceiling,owner_action,report_rule:REPORT_RULE});

/** @param receipt public outbox receipt (status, blocked_by?)
 *  @param freshness gate.activity result (mac_seen_recently)
 *  @param completion true only when a native completed state and a correlated reply are confirmed
 *  @param intoRunningTurn true only when the last check showed an earlier turn still running */
export function deliveryView(receipt,freshness={},completion=false,intoRunningTurn=false) {
  switch(receipt?.status) {
    case 'leased':return view('delivery_in_progress','queued');
    case 'queued': {
      if(['needs_confirmation','uncertain'].includes(receipt.blocked_by?.status))return view('needs_confirmation','none','reconfirm','needs_confirmation_blocked');
      return freshness.mac_seen_recently===false?view('queued_mac_offline','queued'):view('queued_waiting_for_mac','queued');
    }
    case 'accepted':return completion?view('completed_confirmed','completed'):view('accepted_by_session','accepted','none',intoRunningTurn?'accepted_into_running_turn':'accepted_by_session');
    case 'needs_confirmation':return view('needs_confirmation','none','reconfirm');
    case 'cancelled':return view('cancelled','none');
    case 'failed':return view('failed','none','retry');
    case 'expired':return view('expired','none');
    default:return view('uncertain','none');
  }
}

export function queueChangeView(action,outcome) {
  const verb=action==='edit'?'edit':'cancel';
  const says={
    edited:'I updated the queued message in place. OpenCode had not picked it up when I changed it.',
    unchanged:'The queued message already has that text. I did not make another change.',
    cancelled:SAYS.cancelled,
    already_cancelled:'That message was already cancelled. The session never got it.',
    already_accepted:'OpenCode already accepted that message. I cannot '+verb+' it from the outbound queue.',
    delivery_started:'The Mac already picked up that message. I could not '+verb+' it, and OpenCode has not confirmed acceptance.',
    delivery_unknown:'I could not '+verb+' that message. The Mac may already have handed it to OpenCode.',
    expired:'That request expired. I did not '+verb+' it.',
    failed:'The Mac reported a failed handoff. I did not '+verb+' the message.',
    held:'The session changed, so the message is held. I cannot edit it or release it from the queue.',
    revision_conflict:'The queued text changed since you found it. I did not '+verb+' it.',
    not_found:'I could not find that outbound message on this connection. No change was made.',
  };
  return {say_to_owner:says[outcome],report_rule:QUEUE_CHANGE_RULE};
}

export function queueChangeError(code) {
  const says={
    unauthorized:'This connection needs a new sign-in before it can change the queue.',
    write_permission_required:'This connection does not have permission to change the queue.',
    invalid_edit_text:'The replacement must contain text, without null characters.',
    message_reference_required:'Supply the message ID or operation ID of the one outbound message to change.',
  };
  return {error:code,say_to_owner:Object.hasOwn(says,code)?says[code]:'I could not confirm the queue change. Check the message status before retrying.',report_rule:QUEUE_CHANGE_RULE};
}

const err=(delivery_state,say,next_step,{sent=false,retry_same_operation=false,owner_action='none'}={})=>({
  delivery_state,sent,claim_ceiling:'none',say_to_owner:SAYS[say]??say,owner_action,next_step,retry_same_operation});

const STALE='Re-read the session, tell the owner what changed in one sentence, ask yes or no once, then call send_session_message with a NEW operation_id only after a clear yes.';
const ERRORS={
  context_changed_re_read_and_confirm:()=>err('rejected_stale_context','rejected_stale_context',STALE,{owner_action:'reconfirm'}),
  history_changed_re_read_and_confirm:()=>err('rejected_stale_context','rejected_stale_context',STALE,{owner_action:'reconfirm'}),
  device_disconnected:()=>err('not_sent','Not sent. Your Mac connector is not connected.','Tell the owner. Do not retry.'),
  session_not_found:()=>err('not_sent','Not sent. I cannot find that session.','Ask the owner which session they mean.'),
  write_permission_required:()=>err('not_sent','Not sent. This connection cannot send.','Tell the owner to check the AgentVoice connection.'),
  operation_id_conflict:()=>err('not_sent','Not sent. I reused an id with different text.','Ask once if the owner still wants it, then use a NEW operation_id.'),
  invalid_message:()=>err('not_sent','Not sent. My request was malformed.','Fix the arguments and retry once with the same operation_id and text.',{retry_same_operation:true}),
  invalid_read_context:()=>err('not_sent','Not sent. My request was malformed.','Re-read the session and retry once.',{retry_same_operation:true}),
  unauthorized:()=>err('not_sent','Not sent. The connection needs a new sign-in.','Tell the owner.'),
  message_not_found:()=>err('not_sent','Nothing was sent with that id.','Do not claim a send. Ask the owner whether to send it now.'),
  message_reference_required:()=>err('not_sent','Supply a message ID or operation ID.','Find the exact message with list_outbound_messages.'),
  cannot_cancel_admitted_or_inflight_message:()=>err('uncertain','I could not cancel it. OpenCode may already have accepted it.','Call message_status for this operation_id before saying anything else.',{sent:null}),
  receipt_conflict:()=>err('uncertain','uncertain','Call message_status for this operation_id before saying anything else.',{sent:null}),
  invalid_directory:()=>err('not_sent','Not started. That path is not a usable directory.','Look up list_frequent_directories(query) and use a canonical project path before asking the owner. Corrected arguments need a new operation_id.',{retry_same_operation:false}),
  directory_not_allowed:()=>err('not_sent','Not started. That directory is not allowed.','Ask for a project folder under the home directory, not a system or credential folder.'),
  invalid_start:()=>err('not_sent','Not started. My request was malformed.','Fix the arguments and retry once with the same operation_id.',{retry_same_operation:true}),
  start_not_found:()=>err('not_sent','Nothing was started with that id.','Do not claim a session exists.'),
};

const START_WRITE_ERRORS={
  device_disconnected:()=>err('not_sent','Not started. Your Mac connector is not connected.','Tell the owner. Do not retry.'),
  write_permission_required:()=>err('not_sent','Not started. This connection cannot start sessions.','Tell the owner to check the BetterAgentView connection.'),
  operation_id_conflict:()=>err('uncertain','The changed request was not saved. The original start may already have created a session.','Inspect existing_start or call start_status with the SAME operation_id. Do not automatically submit a new operation: that can create a duplicate. Use a new unique operation_id only for a distinct owner-requested start, or after confirming the original failed without creating a session.',{sent:null,retry_same_operation:false}),
  unauthorized:()=>err('not_sent','Not started. The connection needs a new sign-in.','Tell the owner.'),
};

/** A failed write must identify what was attempted. A save error is not a delivery failure. */
export function errorView(code,write_action,start_receipt) {
  if(write_action) {
    const starting=write_action==='start_session';
    const build=(starting&&Object.hasOwn(START_WRITE_ERRORS,code)?START_WRITE_ERRORS[code]:null)
      ??(Object.hasOwn(ERRORS,code)?ERRORS[code]:null);
    const failure_stage=!starting&&code==='session_not_found'?'target_lookup':'save_request';
    const details=build?build():err('uncertain',starting?'I could not confirm that the start request was saved.':'I could not confirm that the send request was saved.','If retrying, reuse the exact operation_id and arguments. Do not submit a new operation.',{sent:null,retry_same_operation:true});
    const existing=starting&&code==='operation_id_conflict'&&start_receipt;
    return {error:code,write_action,failure_stage,...details,...(existing?{existing_start:start_receipt,say_to_owner:existing.session_id?'The changed request was not saved. The original request already created a session.':'The changed request was not saved. Check the original start before creating another session.'}:{}),report_rule:'Use say_to_owner for this write error. Call it a lookup failure only for target_lookup. Do not claim a delivery failure from a save error.'};
  }
  const build=ERRORS[code]??(()=>err('uncertain','Something failed and I do not know if it was sent.','Call message_status for this operation_id before saying anything else.',{sent:null}));
  return {error:code,...build(),report_rule:REPORT_RULE};
}
