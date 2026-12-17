<script lang="ts">
  /**
   * The phone's secure storage did not open, so Chord has nowhere safe to
   * keep its keys and does not pair. There is nothing to tap: the storage
   * is tried again when the app next starts.
   */
  import Closed from "./Closed.svelte";
</script>

<Closed
  testid="unavailable"
  sign="caution"
  title="Chord cannot open secure storage"
  lede="The phone's secure storage did not answer, so Chord cannot keep its keys here. Restart the phone, then open Chord again."
/>
