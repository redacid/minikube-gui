# Розширення, сховища, образи

## Розширення

![Розширення, які можна позначити перед застосуванням](../images/addons.png)

Розширення (addons) — це частини minikube, які можна ввімкнути: панелі керування, сховища, реєстри тощо. **Apply addons**
показує, що пропонує ваша версія minikube. Наведіть мишку на назву, щоб прочитати, що робить розширення.

```sh
mkctl addons --list     # що є; [x] позначає ті, що у ваших налаштуваннях
mkctl addons            # застосувати
```

Після застосування кластер відповідає налаштуванням: позначені розширення ввімкнено, **усі інші вимкнено**, також і ті, які
ви ввімкнули через `minikube addons enable`.

Контролер `ingress` увімкнено завжди, як і один DNS-сервер. Вибір між двома серверами описано в розділі
[DNS комп'ютера](dns.md).

Типово вибрано `default-storageclass`, `storage-provisioner`, `csi-hostpath-driver` і `volumesnapshots`.

## Класи сховища

![Редагування класу сховища](../images/storage.png)

Клас сховища (StorageClass) каже Kubernetes, як створювати томи. Два вже готові й названі як класи AWS, тому маніфести,
написані для EKS, працюють без змін:

| Клас | Хто створює томи | Розширення |
|---|---|---|
| `gp3` | `hostpath.csi.k8s.io`, зі знімками | `csi-hostpath-driver` |
| `efs-sc` | `k8s.io/minikube-hostpath` | `storage-provisioner` |

Від класів AWS у них лише назви. Томи — це теки у VM, без швидкості, обмежень розміру й спільного доступу між нодами, які є у
справжніх.

### Які томи переживають перезапуск

Усі. Система VM працює з оперативної пам'яті, і на диску лежать лише деякі теки. Тому **Apply addons**, що є й частиною
створення кластера, переносить томи `csi-hostpath-driver` (`gp3`) і `storage-provisioner-rancher` в одну з таких тек, `/data`.
Томи `efs-sc`, `standard` і шаблону hostPath і так лежать на диску.

`mkctl` 0.1.0 цього не робив. Якщо кластер створено ним або ви ввімкнули одне з цих розширень через `minikube`, томи досі в
пам'яті та зникнуть, коли кластер зупиниться. **Перш ніж його зупиняти:**

1. Скопіюйте потрібне з томів Rancher local path. Наявні томи лишаються в пам'яті, на диск потрапляють тільки нові.
2. Зупиніть поди, які користуються томами `gp3`. Ці томи копіюються на диск, і все, що записано під час копіювання або після
   нього, втратиться.
3. У новішій версії `mkctl` один раз виконайте **Apply addons** або `mkctl addons`.

Якщо под уже чекає на втрачений том, видаліть под і його заявку (PersistentVolumeClaim) та створіть їх знову.

### Власні класи

Редагуйте класи в **Apply storage classes** або на вкладці **Storage classes** у налаштуваннях. **Add from a template**
створює новий із шаблону:

| Шаблон | Провізіонер | Потрібне розширення |
|---|---|---|
| hostPath, one node (одна нода) | `k8s.io/minikube-hostpath` | `storage-provisioner` |
| CSI hostpath, with snapshots (зі знімками) | `hostpath.csi.k8s.io` | `csi-hostpath-driver` |
| Rancher local path, several nodes (кілька нод) | `rancher.io/local-path` | `storage-provisioner-rancher` |
| Longhorn, copies on several nodes (копії на кількох нодах) | `driver.longhorn.io` | жодного, [встановіть Longhorn](#longhorn) |
| Empty, for any other provisioner (порожній) | ваш | |

Поля класу:

| Поле | У файлі | Що означає |
|---|---|---|
| Name | `name` | На що посилається `storageClassName` у заявці |
| Provisioner | `provisioner` | Програма, яка створює томи |
| Volume after its claim is deleted | `reclaim_policy` | Що робити з томом після видалення заявки: `Delete` — видалити, `Retain` — зберегти дані |
| Create the volume | `volume_binding_mode` | Коли створювати том: `Immediate` — одразу, `WaitForFirstConsumer` — коли він знадобиться поду, на ноді цього пода |
| Volumes can grow | `allow_expansion` | Дозволити збільшувати розмір у заявці, якщо провізіонер це вміє |
| Default class | `default` | Для заявок, які не називають класу. Типовим може бути лише один |
| Parameters of the provisioner | `parameters` | Пари `ключ=значення`, дивіться документацію провізіонера |
| Mount options | `mount_options` | Параметри монтування, наприклад `noatime` |

```sh
mkctl storage --list          # класи в налаштуваннях і в кластері
mkctl storage --templates     # шаблони, які можна вставити у файл налаштувань
mkctl storage                 # застосувати
```

Застосування створює або оновлює позначені класи й видаляє ті, які `mkctl` додав раніше, а ви зняли з них позначку. Чужі
класи ніколи не видаляються. Kubernetes не дозволяє змінити в класі провізіонер, його параметри, долю тому після видалення
заявки та час його створення; тоді `mkctl` видаляє клас і створює його знову. Наявні томи лишаються зі старими параметрами.

### Зробити свій клас типовим

Розширення `default-storageclass` під час кожного запуску знову робить типовим клас `standard` з minikube. Тому зніміть
позначку з цього розширення, виконайте **Apply addons**, а тоді ввімкніть **Default class** для свого класу й виконайте
**Apply storage classes**.

### Longhorn

![Install Longhorn: кроки й налаштування](../images/longhorn.png)

[Longhorn](https://longhorn.io) тримає копії тому на кількох нодах, робить знімки й резервні копії. Йому потрібні програми, яких
немає у стандартному образі VM, тому перш ніж створювати кластер, виберіть [доповнений образ](minikube-iso.md).

**Install Longhorn**, або `mkctl longhorn`, показує його налаштування і що саме буде зроблено, а тоді встановлює й чекає, доки він
буде готовий. Уперше це триває кілька хвилин. Щоб отримати його разом із новим кластером, увімкніть **Install Longhorn with a new
cluster** на вкладці **Longhorn** у налаштуваннях.

Томи створює клас `longhorn`:

```yaml
apiVersion: v1
kind: PersistentVolumeClaim
metadata:
  name: data
spec:
  storageClassName: longhorn
  accessModes: [ReadWriteOnce]
  resources: {requests: {storage: 1Gi}}
```

Щоб змінити налаштування, виконайте дію ще раз. Наявні томи зберігають свою кількість копій і правило видалення. Нову теку
використовують лише ноди, додані пізніше. Новіша версія встановлюється так само: по одній мінорній версії за раз і ніколи назад.

- **Копії.** Кожна копія лежить на окремій ноді. Якщо копій більше, ніж нод, томи працюють, але Longhorn позначає їх як degraded.
- **Кілька класів.** Шаблон **Longhorn, copies on several nodes** створює клас із вашими параметрами.
- **Вебінтерфейс.** `kubectl -n longhorn-system port-forward service/longhorn-frontend 8080:80`, потім відкрийте
  http://localhost:8080.

`mkctl` не видаляє Longhorn: разом із ним зникли б усі його томи. Як це зробити, описано в
[документації Longhorn](https://longhorn.io/docs/latest/deploy/uninstall/).

## metrics-server

```sh
mkctl metrics
```

Встановлює [metrics-server](https://github.com/kubernetes-sigs/metrics-server), який вимірює процесор і пам'ять для `mkctl`,
`kubectl top` та автоматичного масштабування. Показники з'являться приблизно за хвилину. Версія задається в налаштуваннях,
типово `latest`. Розширення `metrics-server` — інший спосіб отримати те саме: користуйтеся чимось одним.

Щоб видалити:

```sh
kubectl delete -f https://github.com/kubernetes-sigs/metrics-server/releases/latest/download/components.yaml
```

## Образи

![Образи на комп'ютері та в кластері](../images/images.png)

Кластер має власне сховище образів, окреме від Docker на вашому комп'ютері. Образ, який ви зібрали, треба скопіювати туди,
перш ніж ним скористається под:

```sh
docker build -t my-app:dev .
```

```sh
mkctl image load my-app:dev
```

У маніфесті вкажіть `imagePullPolicy: IfNotPresent`. Без цього Kubernetes намагатиметься завантажити образ із тегом `latest`,
навіть якщо він уже є. Завантаживши нову збірку під тією самою назвою, перезапустіть поди:
`kubectl rollout restart deployment/my-app`.

| Команда | Що робить |
|---|---|
| `mkctl image list` | Образи в кластері, їхній розмір і чи хтось ними користується |
| `mkctl image pull nginx:1.29` | Завантажити з реєстру в кластер |
| `mkctl image load my-app:dev` | Скопіювати з Docker цього комп'ютера |
| `mkctl image load-archive app.tar` | Завантажити файл, створений через `docker save` |
| `mkctl image remove my-app:dev` | Видалити за назвою |
| `mkctl image prune` | Видалити всі, якими ніхто не користується |

Образ вважається використаним, якщо на нього посилається Pod, Deployment, StatefulSet, DaemonSet, Job або CronJob. Такі
образи видалити не можна.

**Приватні реєстри.** VM не знає ваших паролів до реєстрів. Виконайте `docker pull` на своєму комп'ютері, а потім
`mkctl image load`. Для подів, які завантажують образи самі, створіть
[секрет для завантаження образів](https://kubernetes.io/docs/tasks/configure-pod-container/pull-image-private-registry/).

## Prometheus і Grafana

`mkctl` їх не встановлює, але в кластері вони працюють добре. Через [Helm](https://helm.sh):

```sh
helm repo add prometheus-community https://prometheus-community.github.io/helm-charts
```

```sh
helm install prometheus prometheus-community/kube-prometheus-stack --create-namespace --namespace monitoring
```
