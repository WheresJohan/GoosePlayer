<script lang="ts">
  let {
    label,
    value,
    min,
    max,
    step = 1,
    display,
    onchange,
  }: {
    label: string;
    value: number;
    min: number;
    max: number;
    step?: number;
    display?: string;
    onchange: (value: number) => void;
  } = $props();
</script>

<div class="range-row">
  <span>{label}</span>
  <input
    type="range"
    {min}
    {max}
    {step}
    {value}
    aria-label={label}
    oninput={(event) => onchange(Number((event.currentTarget as HTMLInputElement).value))}
  />
  <output>{display ?? value}</output>
</div>
