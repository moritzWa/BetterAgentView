// Project the shared synthetic rows onto the wire shape the connector now uses.
export function ownerCapture({captured_at,sessions,partial=false,capture_id='owner:fixture'}) {
  return {scope:'paired_owner',version:1,capture_id,captured_at,partial,
    sessions:sessions.map(({group_key,listed,...row})=>row)};
}
export function observedOwner(capture) {
  return {owner_view:ownerCapture(capture),owner_stored_at:capture.captured_at,owner_retained:false};
}
