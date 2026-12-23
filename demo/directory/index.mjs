// Directory Lambda: one HTTP route, one on-demand DynamoDB table.
// The SDK is the one of Lambda's Node runtime: no dependency to ship.
// Item attributes and sort keys (`racine`, `moi`, `fin`, `octets`, `#carnet`) are a
// frozen storage format: the table online holds the logbook of the running calculation.
import { ConditionalCheckFailedException, DynamoDBClient } from '@aws-sdk/client-dynamodb';
import { DeleteCommand, DynamoDBDocumentClient, GetCommand, PutCommand, QueryCommand } from '@aws-sdk/lib-dynamodb';
import { create } from './directory.mjs';

const TableName = process.env.TABLE;
const db = DynamoDBDocumentClient.from(new DynamoDBClient({}));
const s = (ms) => Math.ceil(ms / 1000);

const store = {
  async root(r, t) {
    const { Item: b } = await db.send(new GetCommand({ TableName, Key: { pk: r, sk: 'racine' }, ConsistentRead: true }));
    return b && b.fin > t ? b.moi : null;
  },
  async lease(r, me, t, end) {
    try {
      await db.send(new PutCommand({
        TableName, Item: { pk: r, sk: 'racine', moi: me, fin: end, ttl: s(end) },
        ConditionExpression: 'attribute_not_exists(pk) OR fin <= :t OR moi = :moi',
        ExpressionAttributeValues: { ':t': t, ':moi': me },
      }));
      return me;
    } catch (e) {
      if (!(e instanceof ConditionalCheckFailedException)) throw e;
      return (await store.root(r, t)) || me;
    }
  },
  async release(r, me) {
    try {
      await db.send(new DeleteCommand({
        TableName, Key: { pk: r, sk: 'racine' },
        ConditionExpression: 'moi = :moi', ExpressionAttributeValues: { ':moi': me },
      }));
    } catch (e) {
      if (!(e instanceof ConditionalCheckFailedException)) throw e;
    }
  },
  async post(r, to, l, end) {
    // One letter at most per sender and recipient: no flooding.
    await db.send(new PutCommand({ TableName, Item: { pk: `${r}#${to}`, sk: l.de, octets: l.octets, fin: end, ttl: s(end) } }));
  },
  async collect(r, me, t) {
    const { Items = [] } = await db.send(new QueryCommand({
      TableName, ConsistentRead: true, Limit: 25,
      KeyConditionExpression: 'pk = :pk', ExpressionAttributeValues: { ':pk': `${r}#${me}` },
    }));
    await Promise.all(Items.map(({ pk, sk }) => db.send(new DeleteCommand({ TableName, Key: { pk, sk } }))));
    return Items.filter((l) => l.fin > t).map((l) => ({ de: l.sk, octets: l.octets }));
  },
  async deposit(r, key, octets) {
    await db.send(new PutCommand({ TableName, Item: { pk: `${r}#carnet`, sk: key, octets } }));
  },
  async read(r, after) {
    const d = await db.send(new QueryCommand({
      TableName, ConsistentRead: true,
      KeyConditionExpression: 'pk = :pk', ExpressionAttributeValues: { ':pk': `${r}#carnet` },
      ...(after && { ExclusiveStartKey: { pk: `${r}#carnet`, sk: after } }),
    }));
    return { depots: (d.Items || []).map((x) => x.octets), suite: d.LastEvaluatedKey?.sk ?? null };
  },
};

const serve = create(store, process.env.SOURCE, process.env.REACTIONS.split(','));

export const handler = async (ev) => {
  const body = ev.isBase64Encoded ? Buffer.from(ev.body || '', 'base64').toString() : ev.body;
  const [statusCode, reply] = await serve(body, ev.headers['x-sig'] || '');
  return { statusCode, headers: { 'content-type': 'application/json', 'cache-control': 'no-store' }, body: JSON.stringify(reply) };
};
