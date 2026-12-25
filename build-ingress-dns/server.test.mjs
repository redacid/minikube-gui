import assert from 'node:assert/strict';
import { test } from 'node:test';
import { SERVFAIL, answer, findAddress, parseQuery } from './server.mjs';

const query = (name, type = 1) => {
  const labels = name.split('.').map((l) => Buffer.concat([Buffer.from([l.length]), Buffer.from(l)]));
  return Buffer.concat([Buffer.from('abcd01000001000000000000', 'hex'), ...labels, Buffer.from([0, 0, type, 0, 1])]);
};
const ingress = (ip, ...hosts) => ({
  spec: { rules: hosts.map((host) => ({ host })) },
  status: { loadBalancer: ip ? { ingress: [{ ip }] } : {} },
});
const quiet = (t) => ['log', 'error'].forEach((m) => t.mock.method(console, m, () => {}));

test('each host gets the address of its own ingress', () => {
  const all = [ingress('10.0.0.1', 'a.test'), ingress('10.0.0.2', 'b.test'), ingress('10.0.0.3', 'c.test')];
  assert.equal(findAddress(all, 'b.test'), '10.0.0.2');
  assert.equal(findAddress(all, 'd.test'), undefined);
});

test('an ingress without an address, rules or host is skipped', () => {
  const all = [{ spec: {}, status: {} }, {}, ingress(null, 'a.test'), ingress('10.0.0.9', undefined, 'a.test')];
  assert.equal(findAddress(all, 'a.test'), '10.0.0.9');
});

test('a wildcard serves names below it, an exact host wins', () => {
  const all = [ingress('10.0.0.1', '*.a.test'), ingress('10.0.0.2', 'x.a.test')];
  assert.equal(findAddress(all, 'y.a.test'), '10.0.0.1');
  assert.equal(findAddress(all, 'x.a.test'), '10.0.0.2');
  for (const name of ['a.test', '.a.test', 'ya.test', 'y.a.test.org', 'y.axtest']) {
    assert.equal(findAddress(all, name), undefined, name);
  }
});

test('the reply repeats the question and carries the address', async (t) => {
  quiet(t);
  const packet = query('App.Test');
  const reply = await answer(packet, async () => [ingress('192.168.39.7', 'app.test')]);
  assert.equal(reply.toString('hex', 0, 12), 'abcd81800001000100000000');
  assert.deepEqual(reply.subarray(12, packet.length), packet.subarray(12));
  assert.equal(reply.toString('hex', packet.length), 'c00c000100010000012c0004c0a82707');
});

test('other record types and unknown names get an empty answer', async (t) => {
  quiet(t);
  const list = async () => [ingress('10.0.0.1', 'app.test')];
  for (const packet of [query('app.test', 28), query('none.test')]) {
    const reply = await answer(packet, list);
    assert.deepEqual([reply[3] & 15, reply.readUInt16BE(6), reply.length], [0, 0, packet.length]);
  }
});

test('a failing API is reported as a server failure', async (t) => {
  quiet(t);
  const reply = await answer(query('app.test'), () => Promise.reject(new Error('down')));
  assert.equal(reply[3] & 15, SERVFAIL);
});

test('broken packets and replies are refused', () => {
  const good = query('app.test');
  const reply = Buffer.from(good);
  reply[2] |= 0x80;
  const pointer = Buffer.from(good);
  pointer[12] = 0xc0;
  for (const bad of [Buffer.alloc(0), reply, pointer, good.subarray(0, 15), good.subarray(0, good.length - 1)]) {
    assert.throws(() => parseQuery(bad));
  }
});
