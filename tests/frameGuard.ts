// An engine can lack WebRTC entirely. Only the guard leaves this descriptor.
const guarded = `(function(){
  const d = Object.getOwnPropertyDescriptor(window, 'RTCPeerConnection');
  return !!d && !d.configurable && !d.writable && d.value === undefined;
})()`;

// A JavaScript URL can run in a frame's initial empty document. A message
// queued at load follows any messages posted while the children loaded.
export const guardProbe = `<script>
  const results = document.documentElement.dataset;
  results.rtc = ${guarded};
  results.url = 'blocked';
  onmessage = event => {
    if (event.source === frames[0]) results.nested = event.data;
    if (event.source === frames[1]) results.url = event.data;
    if (event.source === window && event.data === 'loaded') results.loaded = 'yes';
  };
  onload = () => postMessage('loaded', '*');
</script>
<iframe hidden srcdoc="<script>parent.postMessage(${guarded}, '*')</script>"></iframe>
<iframe hidden src="javascript:parent.postMessage(${guarded} ? 'guarded' : 'exposed', '*')"></iframe>`;
