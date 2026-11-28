import type { Settings } from "../lib/useCompanion";
import { CHARACTERS } from "../rig/characters";
import { AuthSection } from "./AuthSection";

interface Props {
  settings: Settings;
  onChange: (patch: Partial<Settings>) => void;
  onClose: () => void;
}

export function SettingsPanel({ settings, onChange, onClose }: Props) {
  return (
    <div className="settings">
      <div className="settings-head">
        <b>Hana settings</b>
        <button className="mini" onClick={onClose} title="Close settings">
          ×
        </button>
      </div>

      <AuthSection />

      <label>
        Character
        <select
          value={settings.character}
          onChange={(e) => onChange({ character: e.target.value })}
        >
          {CHARACTERS.map((c) => (
            <option key={c.id} value={c.id}>
              {c.name} · {c.kind}
            </option>
          ))}
        </select>
      </label>

      <label>
        Character Size
        <select
          value={settings.characterSize}
          onChange={(e) =>
            onChange({ characterSize: e.target.value as "compact" | "normal" | "large" })
          }
        >
          <option value="compact">Compact (85%)</option>
          <option value="normal">Normal (100%)</option>
          <option value="large">Large (115%)</option>
        </select>
      </label>

      <label>
        Character Position
        <select
          value={settings.characterPosition}
          onChange={(e) =>
            onChange({ characterPosition: e.target.value as "left" | "center" | "right" })
          }
        >
          <option value="left">Left Stage</option>
          <option value="center">Centered</option>
          <option value="right">Right Stage</option>
        </select>
      </label>

      <label>
        Water
        <select
          value={settings.waterMin}
          onChange={(e) => onChange({ waterMin: Number(e.target.value) })}
        >
          {[20, 30, 45, 60].map((n) => (
            <option key={n} value={n}>
              {n} min
            </option>
          ))}
        </select>
      </label>

      <label>
        Eye rest
        <select
          value={settings.eyeMin}
          onChange={(e) => onChange({ eyeMin: Number(e.target.value) })}
        >
          {[15, 20, 30, 40].map((n) => (
            <option key={n} value={n}>
              {n} min
            </option>
          ))}
        </select>
      </label>

      <label>
        Focus
        <select
          value={settings.focusMin}
          onChange={(e) => onChange({ focusMin: Number(e.target.value) })}
        >
          {[25, 40, 50, 60].map((n) => (
            <option key={n} value={n}>
              {n} min
            </option>
          ))}
        </select>
      </label>

      <label className="toggle">
        <span>Quiet focus mode</span>
        <input
          type="checkbox"
          checked={settings.quiet}
          onChange={(e) => onChange({ quiet: e.target.checked })}
        />
      </label>

      <p>No microphone, voice, or screen capture.</p>
    </div>
  );
}
