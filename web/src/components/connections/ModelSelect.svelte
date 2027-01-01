<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The model of a profile. Nothing when its server offers no choice. -->
<script lang="ts">
  import ModelPicker from '../ui/ModelPicker.svelte';
  import Select from '../ui/Select.svelte';
  import type { Connection } from '../../lib/api/types';
  import { modelOptions, pickedModel } from '../../lib/connections/add';

  interface Props {
    profile: Connection;
    label: string;
    /** Also show the only model of a server. */
    single?: boolean;
    onpick: (model: string) => void;
  }
  let { profile, label, single = false, onpick }: Props = $props();

  const value = $derived(pickedModel(profile));
  const options = $derived(modelOptions(profile.caps, value, single));
</script>

{#if options.length > 12}
  <ModelPicker models={options} {value} {label} {onpick} />
{:else if options.length}
  <Select {value} {label} {options} onchange={onpick} />
{/if}
