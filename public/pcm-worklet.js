// Sends the microphone's samples to the page in fixed-size chunks.
class PcmCapture extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const chunk = options && options.processorOptions && options.processorOptions.chunk;
    this.size = chunk || 4096;
    this.buffer = new Float32Array(this.size);
    this.filled = 0;
  }

  process(inputs) {
    const input = inputs[0] && inputs[0][0];
    if (!input) return true;
    for (let i = 0; i < input.length; i++) {
      this.buffer[this.filled++] = input[i];
      if (this.filled === this.size) {
        this.port.postMessage(this.buffer.slice(0));
        this.filled = 0;
      }
    }
    return true;
  }
}

registerProcessor("pcm-capture", PcmCapture);
