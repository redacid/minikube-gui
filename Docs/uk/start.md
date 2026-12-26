# Початок роботи

Від порожнього комп'ютера до застосунку, який відкривається в браузері за власним іменем.

Інтерфейс програми англійський, тому назви кнопок і полів тут наведено так, як ви їх побачите на екрані.

## Що потрібно

- Linux на x86_64: Debian 12, Ubuntu 22.04, Mint 21, Fedora або новіші.
- Процесор з віртуалізацією, увімкненою в BIOS чи UEFI. Якщо вона є, `ls /dev/kvm` покаже файл.
- Достатньо пам'яті й місця для кластера. Типово це 8 процесорів, 16 ГБ пам'яті та диск на 30 ГБ; якщо у вас менше,
  зменште їх у налаштуваннях. Щоб просто спробувати, вистачить 2 процесорів і 4 ГБ.

`mkctl` складається з одного файлу. Для роботи він запускає інші програми:

| Програма | Для чого | Пакет у Debian та Ubuntu |
|---|---|---|
| `minikube`, `kubectl` | для всього | `mkctl install` завантажить обидві |
| `curl` | щоб їх завантажити | `curl` |
| libvirt і KVM | типовий драйвер `kvm2` | `libvirt-daemon-system`, `libvirt-clients`, `qemu-system-x86` |
| NetworkManager і dnsmasq | [DNS комп'ютера](dns.md) | `network-manager`, `dnsmasq-base` |
| `growpart`, `e2fsck`, `resize2fs` | [збільшення диска VM](cluster.md#збільшити-диск) | `cloud-guest-utils`, `e2fsprogs` |
| Docker | копіювання локальних образів у кластер; необов'язково | пакети самого Docker |

Для `kvm2` ваш користувач має бути в групі `libvirt`. Після цієї команди вийдіть із системи та зайдіть знову:

```sh
sudo usermod -aG libvirt "$USER"
```

Інші [драйвери](settings.md#cluster) теж працюють, але `mkctl` перевірено саме з `kvm2`, і лише з ним можна збільшити диск.

## Встановлення

Завантажте пакет зі сторінки [Releases](https://github.com/redacid/minikube-gui/releases). Релізи з назвою "VM image" — це
інше: [образи для кластера](minikube-iso.md).

```sh
sudo apt install ./mkctl_*_amd64.deb      # Debian, Ubuntu, Mint
```

```sh
sudo dnf install ./mkctl-*.x86_64.rpm     # Fedora
```

Для інших систем є `tar.gz` із самою програмою: покладіть `mkctl` у теку з `PATH`. Контрольні суми всіх файлів — у
`SHA256SUMS`:

```sh
sha256sum --check --ignore-missing SHA256SUMS
```

Потім встановіть `kubectl` і `minikube`, якщо їх ще немає:

```sh
mkctl install
```

Вони потраплять у `/usr/local/bin`, для цього [може знадобитися ваш пароль](interfaces.md#паролі). Як вибрати версії та теку, описано в розділі
[Інструменти](tools.md).

## Перший кластер

**У вікні:**

1. Відкрийте **mkctl** з меню програм або виконайте `mkctl gui`.
2. На сторінці **Settings** перегляньте вкладки **Cluster** і **Resources**. Якщо щось змінили, натисніть **Save**.
3. На сторінці **Cluster** натисніть **Deploy new cluster**. Виведення з'явиться внизу.

**У текстовому інтерфейсі:**

1. Виконайте `mkctl tui`.
2. `Tab` відкриває налаштування. `PgDn` — наступна вкладка, `Enter` — змінити, `s` — зберегти, `Tab` — назад.
3. Виберіть **Deploy new cluster** стрілками й натисніть `Enter`.

**У командному рядку**, зі збереженими налаштуваннями або з типовими, якщо ви нічого не зберігали:

```sh
mkctl deploy
```

Коли VM запуститься, програма може попросити [ваш пароль](interfaces.md#паролі). Він потрібен для останнього кроку — [DNS комп'ютера](dns.md).

Перший раз це триває кілька хвилин, бо minikube завантажує образ VM і Kubernetes. Якщо якийсь крок не вдався, дивіться
[Якщо створення зупинилося на півдорозі](cluster.md#якщо-створення-зупинилося-на-півдорозі).

Тепер `kubectl` працює з цим кластером:

```sh
kubectl get nodes
```

## Перший застосунок

Приклад використовує три речі, які налаштував `mkctl`: клас сховища, ingress і DNS. Збережіть його як `hello.yaml`:

```yaml
apiVersion: v1
kind: PersistentVolumeClaim
metadata: {name: hello}
spec:
  storageClassName: efs-sc
  accessModes: [ReadWriteOnce]
  resources: {requests: {storage: 1Gi}}
---
apiVersion: apps/v1
kind: Deployment
metadata: {name: hello}
spec:
  selector: {matchLabels: {app: hello}}
  template:
    metadata: {labels: {app: hello}}
    spec:
      initContainers:
        - name: page
          image: nginx:1.29
          command: [sh, -c, "echo 'Hello from the cluster' > /data/index.html"]
          volumeMounts: [{name: data, mountPath: /data}]
      containers:
        - name: web
          image: nginx:1.29
          ports: [{containerPort: 80}]
          volumeMounts: [{name: data, mountPath: /usr/share/nginx/html}]
      volumes:
        - name: data
          persistentVolumeClaim: {claimName: hello}
---
apiVersion: v1
kind: Service
metadata: {name: hello}
spec:
  selector: {app: hello}
  ports: [{port: 80}]
---
apiVersion: networking.k8s.io/v1
kind: Ingress
metadata: {name: hello}
spec:
  ingressClassName: nginx
  rules:
    - host: hello.minikube
      http:
        paths:
          - path: /
            pathType: Prefix
            backend: {service: {name: hello, port: {number: 80}}}
```

Створіть його й дочекайтеся готовності:

```sh
kubectl apply -f hello.yaml
```

```sh
kubectl rollout status deployment/hello
```

Ім'я запрацює протягом хвилини, коли ingress отримає адресу. Відкрийте <http://hello.minikube> або виконайте:

```sh
curl http://hello.minikube
```

Будь-яке інше ім'я в домені `.minikube` запрацює так само, щойно його вкаже якийсь Ingress. На сторінці **Cluster** і в
`mkctl status` тепер видно цей ingress і том.

Видаліть приклад:

```sh
kubectl delete -f hello.yaml
```

## Щодня

```sh
mkctl stop       # звільняє процесор і пам'ять
mkctl start      # повертає кластер
mkctl destroy    # видаляє кластер і все, що в ньому є
```

Томи переживають зупинку. Лише кластер, створений `mkctl` 0.1.0, потребує
[підготовки](components.md#які-томи-переживають-перезапуск), інакше втратить томи `gp3`.

## Оновити та видалити mkctl

Вікно й текстовий інтерфейс шукають нову версію під час запуску, а далі щогодини. Якщо вона є, у вікні під сторінками
з'являється кнопка **Update to ...**, а текстовий інтерфейс пропонує клавішу `u`. Щоб перевірити негайно, натисніть
**Check for updates** на сторінці **Tools** або `u`. Команди самі нічого не перевіряють:

```sh
mkctl update --check    # чи є нова версія
mkctl update            # встановити її
```

Спершу ви бачите, що буде зроблено, і без вашої згоди нічого не встановлюється. `mkctl` завантажує файл зі сторінки релізу,
звіряє його SHA-256 і замінює себе так, як був установлений: пакет deb чи rpm — через менеджер пакетів, окремий файл — новим
файлом. Потім натисніть **Restart mkctl** або ще раз `u`. Налаштування й кластери лишаються.

Щоб вимкнути перевірки, вимкніть **Look for new versions of mkctl at the start and every hour** на вкладці **Application** у
налаштуваннях. Версія 0.1.1 і старіші не вміють оновлюватися самі: встановіть новий пакет поверх старого.

Перш ніж видаляти `mkctl`, поверніть комп'ютеру його власний DNS і видаліть кластер, якщо він більше не потрібен:

```sh
mkctl dns restore
```

```sh
mkctl destroy
```

```sh
sudo apt remove mkctl     # Fedora: sudo dnf remove mkctl
```

Ваші налаштування лишаться в `~/.config/mkctl`. Усе інше перелічено в розділі
[Що mkctl змінює на комп'ютері](troubleshooting.md#що-mkctl-змінює-на-компютері).
