import { MediaTypeScope } from "./profiles/common";
import { DelayProfiles } from "./profiles/DelayProfiles";
import { QualityProfiles } from "./profiles/QualityProfiles";
import { ReleaseProfiles } from "./profiles/ReleaseProfiles";

export function ProfilesPage() {
  return (
    <MediaTypeScope>
      {(media) => (
        <div className="flex flex-col gap-10">
          <QualityProfiles media={media} />
          <ReleaseProfiles media={media} />
          <DelayProfiles media={media} />
        </div>
      )}
    </MediaTypeScope>
  );
}
