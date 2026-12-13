import React from "react";

export function SettingGroup({ title, children }) {
  return <section className="pref-group">
    <h4>{title}</h4>
    <div>{children}</div>
  </section>;
}

export function SettingRow({ label, children }) {
  return <label className="pref-row"><span>{label}</span>{children}</label>;
}

export function Choice({ label, value, options, onChange, disabled }) {
  return <SettingRow label={label}>
    <select disabled={disabled} value={value} onChange={e => onChange(e.target.value)}>
      {Object.entries(options).map(([key, text]) =>
        <option key={key} value={key}>{text}</option>)}
    </select>
  </SettingRow>;
}

export function Switch({ label, value, onChange }) {
  return <SettingRow label={label}>
    <input type="checkbox" role="switch" checked={value}
      onChange={e => onChange(e.target.checked)} />
  </SettingRow>;
}

export function Steps({ label, value, labels, description, override, onChange }) {
  const current = override || labels[value];
  return <div className="pref-steps">
    <div><strong>{label}</strong><output>{current}</output></div>
    <p>{description}</p>
    <input type="range" min={0} max={labels.length - 1} step={1}
      value={value} aria-label={label} aria-valuetext={current}
      style={{ "--fill": value * 100 / (labels.length - 1) + "%" }}
      onChange={e => onChange(e.target.valueAsNumber)}
      onClick={e => { if (override) onChange(e.currentTarget.valueAsNumber); }} />
    <div>{labels.map((text, index) =>
      <button key={text} type="button" aria-pressed={!override && index === value}
        onClick={() => onChange(index)}>{text}</button>)}</div>
  </div>;
}
