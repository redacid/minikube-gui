// DNS server that answers with the address of the ingress controller for every host of an Ingress.
// Based on minikube-ingress-dns by Cryptex Labs (MIT), which answers with the address of its own pod.
import { createSocket } from 'node:dgram';
import { readFile } from 'node:fs/promises';
import { request } from 'node:https';

const ACCOUNT = '/var/run/secrets/kubernetes.io/serviceaccount';
const TTL = 300;
const TYPE_A = 1;
const TYPE_ANY = 255;
const CLASS_IN = 1;
export const NOERROR = 0;
export const SERVFAIL = 2;

/** The first question of a query. Throws if the packet is not a query. */
export function parseQuery(packet) {
  if (packet.length < 12 || packet[2] & 0x80 || packet.readUInt16BE(4) === 0) throw new Error('not a query');
  const labels = [];
  let at = 12;
  while (packet.readUInt8(at) !== 0) {
    const length = packet[at];
    if (length > 63 || at + 1 + length > packet.length) throw new Error('bad name');
    labels.push(packet.toString('latin1', at + 1, at + 1 + length));
    at += 1 + length;
  }
  const type = packet.readUInt16BE(at + 1);
  const end = at + 5;
  if (end > packet.length) throw new Error('packet is cut');
  return { name: labels.join('.').toLowerCase(), type, end };
}

/** Without an address the answer is empty: the name has no record of this type. */
export function buildReply(packet, question, address, code = NOERROR) {
  const header = Buffer.alloc(12);
  packet.copy(header, 0, 0, 2);
  // Response; opcode and "recursion desired" as in the query; recursion available.
  header[2] = 0x80 | (packet[2] & 0x79);
  header[3] = 0x80 | code;
  header.writeUInt16BE(1, 4);
  const parts = [header, packet.subarray(12, question.end)];
  if (address) {
    header.writeUInt16BE(1, 6);
    const record = Buffer.alloc(16);
    record.writeUInt16BE(0xc00c, 0); // The name is the one in the question.
    record.writeUInt16BE(TYPE_A, 2);
    record.writeUInt16BE(CLASS_IN, 4);
    record.writeUInt32BE(TTL, 6);
    record.writeUInt16BE(4, 10);
    record.set(address.split('.').map(Number), 12);
    parts.push(record);
  }
  return Buffer.concat(parts);
}

/** Address of the ingress that serves the name; an exact host wins over a wildcard. */
export function findAddress(ingresses, name) {
  let wildcard;
  for (const { spec, status } of ingresses) {
    // Empty until the controller has picked up a new ingress.
    const address = status?.loadBalancer?.ingress?.find((i) => i.ip)?.ip;
    if (!address) continue;
    for (const { host } of spec?.rules ?? []) {
      if (host === name) return address;
      if (host?.startsWith('*.') && name.endsWith(host.slice(1)) && name.length >= host.length) wildcard ??= address;
    }
  }
  return wildcard;
}

async function listIngresses() {
  // Read every time: Kubernetes replaces the token about once an hour.
  const [token, ca] = await Promise.all([readFile(`${ACCOUNT}/token`, 'utf8'), readFile(`${ACCOUNT}/ca.crt`)]);
  const { KUBERNETES_SERVICE_HOST: host, KUBERNETES_SERVICE_PORT: port } = process.env;
  const options = { host, port, ca, path: '/apis/networking.k8s.io/v1/ingresses', timeout: 3000 };
  return new Promise((resolve, reject) => {
    const call = request({ ...options, headers: { authorization: `Bearer ${token.trim()}` } }, async (response) => {
      try {
        const body = (await response.toArray()).join('');
        if (response.statusCode !== 200) throw new Error(`the API answered ${response.statusCode}: ${body}`);
        resolve(JSON.parse(body).items);
      } catch (error) {
        reject(error);
      }
    });
    call.on('timeout', () => call.destroy(new Error('the API did not answer in time')));
    call.on('error', reject);
    call.end();
  });
}

export async function answer(packet, list) {
  const question = parseQuery(packet);
  try {
    const wanted = question.type === TYPE_A || question.type === TYPE_ANY;
    const address = wanted ? findAddress(await list(), question.name) : undefined;
    if (wanted) console.log(`${question.name} -> ${address ?? 'no ingress'}`);
    return buildReply(packet, question, address);
  } catch (error) {
    console.error(`${question.name}: ${error.message}`);
    return buildReply(packet, question, undefined, SERVFAIL);
  }
}

if (import.meta.main) {
  const port = Number(process.env.DNS_PORT ?? 53);
  const socket = createSocket(process.env.POD_IP?.includes(':') ? 'udp6' : 'udp4');
  socket.on('message', async (packet, client) => {
    try {
      const reply = await answer(packet, listIngresses);
      socket.send(reply, client.port, client.address);
    } catch (error) {
      console.error(`ignored a packet from ${client.address}: ${error.message}`);
    }
  });
  socket.bind(port, process.env.POD_IP, () => console.log(`Listening on ${process.env.POD_IP} port ${port}`));
  // The first process of a container gets no default handler, and stopping the pod would take 30 seconds.
  for (const signal of ['SIGTERM', 'SIGINT']) process.on(signal, () => process.exit(0));
}
