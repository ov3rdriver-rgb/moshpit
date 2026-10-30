// The right-click menu on a picture clip.
import { CLIP_COLORS, transitionTarget } from '@moshpit/engine';
import { useEffect } from 'react';
import { Popup } from './Popup';
import { tryRun } from '../controller';
import { linkPartner, toggleEnabled, toggleLink } from '../edits';
import { canCodecMosh, codecMoshClip, spliceTarget } from '../moshes';
import { actions, currentComp, store, useApp } from '../store';
import { breakApartSelected, combineSelected, copySelected, deleteSelectedClip, duplicateSelected, openGroup } from './Timeline';
import { groupOf } from '@moshpit/project';

export function ClipMenu() {
  const menu = useApp((s) => s.clipMenu);
  const comp = useApp(currentComp);
  useEffect(() => {
    if (!menu) return;
    const close = () => store.setState({ clipMenu: null });
    window.addEventListener('pointerdown', close);
    window.addEventListener('keydown', close);
    return () => {
      window.removeEventListener('pointerdown', close);
      window.removeEventListener('keydown', close);
    };
  }, [menu]);
  if (!menu) return null;
  const clip = comp.tracks.flatMap((t) => t.clips).find((k) => k.id === menu.clip);
  if (!clip) return null;
  const item = (label: string, title: string, fn: () => void, disabled = false) => (
    <button
      type="button" title={title} disabled={disabled}
      onPointerDown={(e) => e.stopPropagation()}
      onClick={() => {
        store.setState({ clipMenu: null });
        fn();
      }}
    >
      {label}
    </button>
  );
  const inside = menu.frame > clip.start && menu.frame < clip.start + clip.length;
  const track = comp.tracks.find((t) => t.clips.includes(clip))!;
  const nextClip = transitionTarget(track, clip);
  return (
    <Popup x={menu.x} y={menu.y}>
      {item('Split here', 'Cut the clip where you right-clicked', () => tryRun('clip.split', { clip: clip.id, frame: menu.frame }), !inside)}
      {item('Copy', 'Copy the clip (Ctrl/Cmd+C)', () => copySelected())}
      {item('Duplicate', 'A copy right after it (Ctrl/Cmd+D)', duplicateSelected)}
      {item(clip.disabled ? 'Enable clip' : 'Disable clip', 'A disabled clip stays on the timeline but doesn\'t render (D)', toggleEnabled)}
      {clip.link
        ? item('Unlink sound', 'Picture and sound edit on their own (Ctrl/Cmd+L)', () => toggleLink(clip.id))
        : linkPartner(clip.id) && item('Link sound', 'Picture and sound move, trim, split and delete together (Ctrl/Cmd+L)', () => toggleLink(clip.id))}
      {groupOf(store.getState().project, clip.id) && item('Open group', 'Edit the tracks inside this group (double-click)', () => openGroup(clip.id))}
      {groupOf(store.getState().project, clip.id) &&
        item('Ungroup', 'Put the grouped tracks back here (this clip\'s chain is dropped)', () => {
          const n = clip.chain.length;
          if (n && !window.confirm(`Ungroup and drop the ${n} effect${n === 1 ? '' : 's'} on the group?`)) return;
          tryRun('track.ungroup', { clip: clip.id });
        })}
      {clip.transition
        ? item('Remove transition', 'Cut straight to the next clip again (Ctrl/Cmd+T)', () => tryRun('clip.transition', { clip: clip.id, type: 'none' }))
        : item('Transition into next clip', 'A dissolve over the next clip\'s first frames; pick another kind in the Clip tab under Transition (Ctrl/Cmd+T)', () => {
            tryRun('clip.transition', { clip: clip.id, type: 'dissolve' });
            store.setState({ clipId: clip.id, tab: 'clip' });
          }, !nextClip)}
      {item('Delete', 'Remove, leaving a gap (Delete)', () => deleteSelectedClip(false))}
      {item('Ripple delete', 'Remove and close the gap (Shift+Delete)', () => deleteSelectedClip(true))}
      {clip.kind === 'media'
        ? item('Make mosh clip', 'Turn it into a mosh clip: several sources and a base mix', () => tryRun('clip.convert', { clip: clip.id }))
        : item('Break apart', 'Split a mosh clip into media clips on stacked tracks', breakApartSelected)}
      {canCodecMosh(clip) && item('Codec mosh: drop keyframes', 'A real broken-codec mosh: re-encodes the clip and drops its keyframes (at scene cuts and markers), so motion smears over old pictures. Adds the result to the bin', () => void codecMoshClip(clip.id, false))}
      {canCodecMosh(clip) && item('Codec mosh into next clip', 'Splices the motion of the next clip onto the picture of this one (its keyframe dropped), and joins the two into one moshed clip', () => void codecMoshClip(clip.id, true), !spliceTarget(clip.id))}
      {item('Combine selected', 'Combine the selected clips into one mosh clip (Ctrl/Cmd+G)', combineSelected, store.getState().selected.length < 1)}
      <div className="swatches" title="Clip colour">
        <button
          type="button" className="swatch none" title="No colour" onPointerDown={(e) => e.stopPropagation()}
          onClick={() => {
            store.setState({ clipMenu: null });
            colour('none');
          }}
        />
        {CLIP_COLORS.map((c) => (
          <button
            key={c} type="button" className="swatch" data-color={c} title={`Colour: ${c}`} onPointerDown={(e) => e.stopPropagation()}
            onClick={() => {
              store.setState({ clipMenu: null });
              colour(c);
            }}
          />
        ))}
      </div>
    </Popup>
  );
}

/** Colour every selected clip (one undo step). */
function colour(color: string) {
  const key = `colour:${Date.now()}`;
  for (const id of store.getState().selected) tryRun('clip.set', { clip: id, color }, key);
  actions.endGesture();
}
