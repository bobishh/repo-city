import initialize, { BrowserNode } from "/sdk/meta_mesh.js";

const MAX_BYTES = 32 * 1024;
const links = new Map();
let node;

async function echo(stream) {
  try {
    const data = await stream.read(MAX_BYTES);
    await stream.send(data);
    await stream.closeSend();
  } finally {
    stream.free();
  }
}

async function serve(connection) {
  try {
    while (true) {
      const stream = await connection.acceptStream();
      void echo(stream).catch(error => console.warn("Echo stream ended", String(error)));
    }
  } catch {
    // Closing a link ends the accept loop on the peer.
  } finally {
    connection.free();
  }
}

async function accept(acceptor) {
  try {
    for (let connection; (connection = await acceptor.accept());) {
      void serve(connection);
    }
  } finally {
    acceptor.free();
  }
}

window.meshLab = {
  async start(relay) {
    await initialize();
    node = await BrowserNode.start(undefined, [relay]);
    const acceptor = await node.accept();
    void accept(acceptor).catch(error => console.warn("Acceptor ended", String(error)));
    await node.waitForRelayUrl();
    return node.endpointId;
  },

  async dial({ peer, link, direct, relay }) {
    const connection = direct ? await node.dialWebRtc(peer) : await node.dialRelay(peer, relay);
    links.set(link, connection);
    return { transport: connection.transport, remote: connection.remoteEndpointId };
  },

  async exchange({ link, data }) {
    const stream = await links.get(link).openStream();
    try {
      await stream.send(Uint8Array.fromBase64(data));
      await stream.closeSend();
      return (await stream.read(MAX_BYTES)).toBase64();
    } finally {
      stream.free();
    }
  },

  async close(link) {
    const connection = links.get(link);
    links.delete(link);
    try {
      await connection.close();
    } finally {
      connection.free();
    }
  },
};
