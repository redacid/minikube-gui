# Доповнені образи VM

В образі VM, який постачає minikube, немає того, що потрібно Longhorn і KubeVirt: програм для iSCSI, nftables, ipset і деяких
опцій ядра. На сторінці [Releases](https://github.com/redacid/minikube-gui/releases) релізи з назвою "VM image" містять образи,
де все це є. Сам minikube лишається офіційним.

Образи працюють із драйверами, які запускають VM, наприклад `kvm2`, `qemu2` і `virtualbox`, на x86_64. Драйвери без VM, як-от
`docker` і `none`, образом не користуються.

## Скористатися образом

1. У налаштуваннях, на вкладці **VM image and KVM**, виберіть для **VM image** значення `patched` і збережіть.
2. Створіть новий кластер. Наявний лишається з тим образом, з яким його створили.

Або для одного кластера, не змінюючи налаштувань:

```sh
mkctl deploy --vm-image patched
```

`mkctl` знаходить образ для вашого minikube, завантажує близько 400 МБ, звіряє контрольну суму SHA-256 і лише тоді створює
кластер. Наступний кластер бере той самий файл із `~/.minikube/cache/iso`. Образ кластера показує `mkctl status`.

Образи є лише для деяких версій minikube. Підходить і образ для іншого виправлення тієї ж версії, наприклад 1.38.1 для
minikube 1.38.0. Якщо образу немає, `mkctl` зупиниться, нічого не створивши, і назве доступні версії;
[установіть одну з них](tools.md) або лишіть `standard`.

### Власний образ

**Open file** біля **Own VM image** вибирає `.iso` на цьому комп'ютері. Можна вказати й адресу. У командному рядку:

```sh
mkctl deploy --vm-image target/iso/minikube-v1.38.1-mkctl.1-amd64.iso
```

Контрольну суму власного образу ніхто не перевіряє, тому звірте її самі: `sha256sum minikube-*.iso`. Не видаляйте файл, доки
існує кластер: з нього запускаються нові ноди.

Запускайте такий кластер через `mkctl start`, а не `minikube start`: той забуває образ, і ноди, додані потім через `minikube`,
отримають стандартний. `mkctl node add` завжди бере образ кластера.

### Longhorn

Задайте для його даних теку в `/data`, наприклад `/data/longhorn` (`defaultSettings.defaultDataPath` у чарті Helm). Типова
`/var/lib/longhorn` лежить в оперативній пам'яті VM і зникає, коли та зупиняється. Якщо нода одна, задайте також одну
репліку. Шифровані томи не працюють: в образі немає `cryptsetup`.

```sh
helm repo add longhorn https://charts.longhorn.io
helm install longhorn longhorn/longhorn --namespace longhorn-system --create-namespace \
  --set defaultSettings.defaultDataPath=/data/longhorn \
  --set defaultSettings.defaultReplicaCount=1 \
  --set persistence.defaultClassReplicaCount=1 \
  --set persistence.defaultClass=false
```

Якщо нод кілька, том може лежати не на тій ноді, де працює його под, а ноди зупиняються по черзі. Тому те, що програма записала
в останні миті й не скинула на диск, втрачається. Зупиняйте такі програми перед `mkctl stop`.

### KubeVirt

Процесор вашого комп'ютера має дозволяти віртуальні машини всередині віртуальних машин:
`cat /sys/module/kvm_*/parameters/nested` показує `Y` або `1`. Далі встановіть оператор і накажіть йому запуститися:

```sh
version=$(curl -fsSL https://storage.googleapis.com/kubevirt-prow/release/kubevirt/kubevirt/stable.txt)
release=https://github.com/kubevirt/kubevirt/releases/download/$version
kubectl apply --server-side -f $release/kubevirt-operator.yaml
kubectl wait --for=condition=Established crd/kubevirts.kubevirt.io
kubectl apply -f $release/kubevirt-cr.yaml
```

Без `--server-side` Kubernetes не прийме перший файл, бо він завеликий.

Longhorn 1.13.1 і KubeVirt 1.10.0 випробувано разом на образах для minikube 1.38.1 і 1.39.0: після `mkctl stop` і
`mkctl start` том зберіг дані, а віртуальна машина запустилася знову.

## Додати щось до образів

Кожна тека в [minikube-iso/features](../../minikube-iso/features) має одне призначення. Усі файли в ній необов'язкові:

| Файл | Що містить |
|---|---|
| `packages` | Опції Buildroot, наприклад `BR2_PACKAGE_NFTABLES=y` |
| `kernel` | Опції ядра, наприклад `CONFIG_NF_TABLES=m` |
| `cmdline` | Параметри запуску ядра |
| `commands` | Програми, які мають бути в готовому образі |
| `check` | Команди, які мають успішно виконатися від root у запущеній VM |

[minikube-iso/versions](../../minikube-iso/versions) перелічує версії minikube, для яких збираються образи, і номер збірки
кожного. Для нової версії додайте рядок. Змінивши теку з доповненнями, збільште номери, бо опубліковані образи ніколи не
перезаписуються.

GitHub Actions збирає те, чого бракує, запускає у VM, виконує перевірки й публікує з гілки `main`. Гілка, назва якої
починається з `iso-`, лише збирає та перевіряє.

## Зібрати самостійно

```sh
make iso ISO=v1.38.1         # потрібні Docker і 30 ГБ; від однієї до трьох годин
make iso-test ISO=v1.38.1    # запускає образ у VM; потрібні KVM і QEMU
```

Образ буде в `target/iso`. Якщо в цій версії ядра чи Buildroot якоїсь опції немає, збірка зупиниться на самому початку. Щоб
знайти потрібні опції, виконайте `make iso-menuconfig-x86_64` або `make linux-menuconfig-x86_64` у копії
[коду minikube](https://minikube.sigs.k8s.io/docs/contrib/building/iso/).
