import { MediaTypeScope } from "./profiles/common";
import { DelayProfiles } from "./profiles/DelayProfiles";
import { MetadataProfiles } from "./profiles/MetadataProfiles";
import { QualityProfiles } from "./profiles/QualityProfiles";
import { ReleaseProfiles } from "./profiles/ReleaseProfiles";

export function ProfilesPage() {
  return (
    <MediaTypeScope>
      {(media) => (
        <div className="flex flex-col gap-10">
          <QualityProfiles media={media} />
          {media.kind === "music" ? <MetadataProfiles /> : null}
          <ReleaseProfiles media={media} />
          <DelayProfiles media={media} />
        </div>
      )}
    </MediaTypeScope>
  );
}
