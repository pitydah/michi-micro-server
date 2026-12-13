
// ── Pure JS SHA-256 (Constant Memory & Insecure HTTP / LAN Safe) ─
function computeBytesSha256(bytes) {
  var K = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2
  ];
  var H = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
  var W = new Int32Array(64);
  var buffer = new Uint8Array(64);
  var bufLen = 0;
  var totalBytes = bytes.length;

  function rotr(x, n) { return (x >>> n) | (x << (32 - n)); }

  function processBlock(block, offset) {
    for (var i = 0; i < 16; i++) {
      var idx = offset + i * 4;
      W[i] = (block[idx] << 24) | (block[idx + 1] << 16) | (block[idx + 2] << 8) | block[idx + 3];
    }
    for (var i = 16; i < 64; i++) {
      var s0 = rotr(W[i - 15], 7) ^ rotr(W[i - 15], 18) ^ (W[i - 15] >>> 3);
      var s1 = rotr(W[i - 2], 17) ^ rotr(W[i - 2], 19) ^ (W[i - 2] >>> 10);
      W[i] = (W[i - 16] + s0 + W[i - 7] + s1) | 0;
    }
    var a = H[0], b = H[1], c = H[2], d = H[3], e = H[4], f = H[5], g = H[6], h = H[7];
    for (var i = 0; i < 64; i++) {
      var S1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
      var ch = (e & f) ^ ((~e) & g);
      var temp1 = (h + S1 + ch + K[i] + W[i]) | 0;
      var S0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
      var maj = (a & b) ^ (a & c) ^ (b & c);
      var temp2 = (S0 + maj) | 0;
      h = g; g = f; f = e; e = (d + temp1) | 0; d = c; c = b; b = a; a = (temp1 + temp2) | 0;
    }
    H[0] = (H[0] + a) | 0; H[1] = (H[1] + b) | 0; H[2] = (H[2] + c) | 0; H[3] = (H[3] + d) | 0;
    H[4] = (H[4] + e) | 0; H[5] = (H[5] + f) | 0; H[6] = (H[6] + g) | 0; H[7] = (H[7] + h) | 0;
  }

  var offset = 0;
  while (offset < bytes.length) {
    if (bufLen > 0) {
      var needed = 64 - bufLen;
      var toCopy = Math.min(needed, bytes.length - offset);
      buffer.set(bytes.subarray(offset, offset + toCopy), bufLen);
      bufLen += toCopy;
      offset += toCopy;
      if (bufLen === 64) {
        processBlock(buffer, 0);
        bufLen = 0;
      }
    } else if (bytes.length - offset >= 64) {
      processBlock(bytes, offset);
      offset += 64;
    } else {
      var rem = bytes.length - offset;
      buffer.set(bytes.subarray(offset, offset + rem), 0);
      bufLen = rem;
      offset += rem;
    }
  }

  buffer[bufLen++] = 0x80;
  if (bufLen > 56) {
    buffer.fill(0, bufLen, 64);
    processBlock(buffer, 0);
    bufLen = 0;
  }
  buffer.fill(0, bufLen, 56);
  var totalBits = totalBytes * 8;
  var highBits = Math.floor(totalBytes / 0x20000000);
  buffer[56] = (highBits >>> 24) & 0xff;
  buffer[57] = (highBits >>> 16) & 0xff;
  buffer[58] = (highBits >>> 8) & 0xff;
  buffer[59] = highBits & 0xff;
  buffer[60] = (totalBits >>> 24) & 0xff;
  buffer[61] = (totalBits >>> 16) & 0xff;
  buffer[62] = (totalBits >>> 8) & 0xff;
  buffer[63] = totalBits & 0xff;
  processBlock(buffer, 0);

  return H.map(function(w) { return (w >>> 0).toString(16).padStart(8, '0'); }).join('');
}

async function computeFileSha256Streaming(file, onProgress) {
  var chunkSize = 1024 * 1024;
  var totalChunks = Math.ceil(file.size / chunkSize) || 1;
  var K = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2
  ];
  var H = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
  var W = new Int32Array(64);
  var buffer = new Uint8Array(64);
  var bufLen = 0;
  var totalBytes = 0;

  function rotr(x, n) { return (x >>> n) | (x << (32 - n)); }

  function processBlock(block, offset) {
    for (var i = 0; i < 16; i++) {
      var idx = offset + i * 4;
      W[i] = (block[idx] << 24) | (block[idx + 1] << 16) | (block[idx + 2] << 8) | block[idx + 3];
    }
    for (var i = 16; i < 64; i++) {
      var s0 = rotr(W[i - 15], 7) ^ rotr(W[i - 15], 18) ^ (W[i - 15] >>> 3);
      var s1 = rotr(W[i - 2], 17) ^ rotr(W[i - 2], 19) ^ (W[i - 2] >>> 10);
      W[i] = (W[i - 16] + s0 + W[i - 7] + s1) | 0;
    }
    var a = H[0], b = H[1], c = H[2], d = H[3], e = H[4], f = H[5], g = H[6], h = H[7];
    for (var i = 0; i < 64; i++) {
      var S1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
      var ch = (e & f) ^ ((~e) & g);
      var temp1 = (h + S1 + ch + K[i] + W[i]) | 0;
      var S0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
      var maj = (a & b) ^ (a & c) ^ (b & c);
      var temp2 = (S0 + maj) | 0;
      h = g; g = f; f = e; e = (d + temp1) | 0; d = c; c = b; b = a; a = (temp1 + temp2) | 0;
    }
    H[0] = (H[0] + a) | 0; H[1] = (H[1] + b) | 0; H[2] = (H[2] + c) | 0; H[3] = (H[3] + d) | 0;
    H[4] = (H[4] + e) | 0; H[5] = (H[5] + f) | 0; H[6] = (H[6] + g) | 0; H[7] = (H[7] + h) | 0;
  }

  for (var ci = 0; ci < totalChunks; ci++) {
    var s = ci * chunkSize;
    var e = Math.min(file.size, s + chunkSize);
    var slice = await file.slice(s, e).arrayBuffer();
    var bytes = new Uint8Array(slice);
    totalBytes += bytes.length;

    var offset = 0;
    while (offset < bytes.length) {
      if (bufLen > 0) {
        var needed = 64 - bufLen;
        var toCopy = Math.min(needed, bytes.length - offset);
        buffer.set(bytes.subarray(offset, offset + toCopy), bufLen);
        bufLen += toCopy;
        offset += toCopy;
        if (bufLen === 64) {
          processBlock(buffer, 0);
          bufLen = 0;
        }
      } else if (bytes.length - offset >= 64) {
        processBlock(bytes, offset);
        offset += 64;
      } else {
        var rem = bytes.length - offset;
        buffer.set(bytes.subarray(offset, offset + rem), 0);
        bufLen = rem;
        offset += rem;
      }
    }
    if (onProgress) onProgress(ci + 1, totalChunks);
  }

  buffer[bufLen++] = 0x80;
  if (bufLen > 56) {
    buffer.fill(0, bufLen, 64);
    processBlock(buffer, 0);
    bufLen = 0;
  }
  buffer.fill(0, bufLen, 56);
  var totalBits = totalBytes * 8;
  var highBits = Math.floor(totalBytes / 0x20000000);
  buffer[56] = (highBits >>> 24) & 0xff;
  buffer[57] = (highBits >>> 16) & 0xff;
  buffer[58] = (highBits >>> 8) & 0xff;
  buffer[59] = highBits & 0xff;
  buffer[60] = (totalBits >>> 24) & 0xff;
  buffer[61] = (totalBits >>> 16) & 0xff;
  buffer[62] = (totalBits >>> 8) & 0xff;
  buffer[63] = totalBits & 0xff;
  processBlock(buffer, 0);

  return H.map(function(w) { return (w >>> 0).toString(16).padStart(8, '0'); }).join('');
}

